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
// Pick the background per launch, as the Electron main process did.
const pick = `<script>document.body.setAttribute("bkid", Math.floor(Math.random() * ${backgrounds}));</script>`;
// The Electron page loads uicore.js and uibinder.js directly. Under Tauri they need the shim's
// `require` first, so the shim loads them in order.
const scripts = /<script src="\.\/assets\/js\/scripts\/uicore\.js"><\/script>\s*<script src="\.\/assets\/js\/scripts\/uibinder\.js"><\/script>/;
if (!scripts.test(html)) throw new Error("app.ejs script tags changed; update render-views.js");
const shimmed = html
  .replace(scripts, '<script src="./assets/js/tauri-shim.js"></script>')
  .replace(/(<body[^>]*>)/, `$1${pick}`);
fs.writeFileSync(path.join(out, "index.html"), shimmed);
fs.cpSync(path.join(root, "app", "assets"), path.join(out, "assets"), { recursive: true });
console.log(`rendered web/index.html (${html.length} bytes)`);
