// Renders app/app.ejs to static HTML in web/ for the Tauri webview (replaces ejs-electron).
const ejs = require("ejs");
const fs = require("fs");
const path = require("path");
const LangLoader = require("../app/assets/js/langloader");

const root = path.join(__dirname, "..");
const out = path.join(root, "web");
const bgDir = path.join(root, "app", "assets", "images", "backgrounds");

LangLoader.setupLanguage();
const backgrounds = fs.readdirSync(bgDir).length;

const html = ejs.render(
  fs.readFileSync(path.join(root, "app", "app.ejs"), "utf8"),
  { bkid: 0, lang: (str, ph) => LangLoader.queryEJS(str, ph) },
  { filename: path.join(root, "app", "app.ejs") },
);

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
// The Electron page loads uicore.js and uibinder.js directly. Under Tauri they need the shim's
// `require` first, so the shim loads them in order.
const scripts = /<script src="\.\/assets\/js\/scripts\/uicore\.js"><\/script>\s*<script src="\.\/assets\/js\/scripts\/uibinder\.js"><\/script>/;
if (!scripts.test(html)) throw new Error("app.ejs script tags changed; update render-views.js");
// Electron used `-webkit-app-region: drag`; Tauri drags from `data-tauri-drag-region` elements.
const dragged = html.replace(
  /<div (id="frameBar"|id="frameMain"|id="frameContentWin"|id="frameTitleDock"|id="frameResizableTop" class="frameDragPadder"|class="frameResizableVert frameDragPadder")/g,
  "<div data-tauri-drag-region $1",
);
const shimmed = dragged
  .replace(
    scripts,
    [
      "./assets/js/tauri-pre.js", "./assets/js/ipcconstants.js",
      "./vendor/helios-distribution-types/type.js", "./vendor/helios-distribution-types/java.js", "./vendor/helios-distribution-types/system.js",
      "./vendor/jquery.js", "./assets/js/tauri-shim.js", "./assets/js/cjs-bundle.js",
      "./assets/js/scripts/uicore.js", "./assets/js/scripts/uibinder.js",
    ].map((src) => `<script src="${src}"></script>`).join("\n    "),
  )
  .replace(/<body /, `<body data-bg-count="${backgrounds}" `);
fs.writeFileSync(path.join(out, "index.html"), shimmed);
fs.mkdirSync(path.join(out, "vendor"), { recursive: true });
fs.copyFileSync(path.join(root, "node_modules", "jquery", "dist", "jquery.min.js"), path.join(out, "vendor", "jquery.js"));
fs.cpSync(path.join(root, "app", "assets"), path.join(out, "assets"), { recursive: true });
console.log(`rendered web/index.html (${html.length} bytes)`);

// helios-distribution-types' spec files are plain CommonJS with no requires: served as scripts.
fs.mkdirSync(path.join(out, "vendor", "helios-distribution-types"), { recursive: true });
for (const f of ["type", "java", "system"]) {
  // Wrapped in a function scope like Node's module system does: a bare `var Type` would become a
  // global and clash with `const { Type } = require(...)` in the renderer scripts.
  const src = fs.readFileSync(path.join(root, "node_modules", "helios-distribution-types", "build", "spec", `${f}.js`), "utf8");
  fs.writeFileSync(path.join(out, "vendor", "helios-distribution-types", `${f}.js`), `(function (exports) {\n${src}\n})(window.exports);\n`);
}

// The app's own CommonJS modules that are not ported yet, wrapped as factories (no eval: the page
// CSP forbids it). tauri-shim.js runs them on first require().
const bundled = {
  authmanager: "authmanager.js",
  discordwrapper: "discordwrapper.js",
  distromanager: "distromanager.js",
  forgepatcher: "forgepatcher.js",
  processbuilder: "processbuilder.js",
  launcherutil: "launcherutil/index.js",
};
const jsDir = path.join(root, "app", "assets", "js");
fs.writeFileSync(
  path.join(out, "assets", "js", "cjs-bundle.js"),
  Object.entries(bundled)
    .map(([name, file]) => `__rlDefine(${JSON.stringify(name)}, function (exports, require, module, __dirname) {\n${fs.readFileSync(path.join(jsDir, file), "utf8")}\n});`)
    .join("\n"),
);
console.log(`bundled ${Object.keys(bundled).length} modules, copied helios-distribution-types`);
