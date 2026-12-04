// Tauri-only. Gives the renderer scripts (written for Electron's nodeIntegration) a `require`
// for the modules that are already ported to Rust. They are thin proxies: every call is a
// synchronous request to the Rust side (see `rlsync` in src-tauri/src/lib.rs), so there is no
// second implementation of the logic here. Modules not ported yet fail loudly on require.
(function () {
  const base = /Windows/.test(navigator.userAgent) ? "http://rlsync.localhost" : "rlsync://localhost";

  function rpc(endpoint, body) {
    const x = new XMLHttpRequest();
    x.open("POST", `${base}/${endpoint}`, false); // synchronous on purpose
    x.setRequestHeader("Content-Type", "text/plain"); // avoids a CORS preflight
    x.send(JSON.stringify(body));
    const r = JSON.parse(x.responseText);
    if (r.err !== undefined) throw new TypeError(r.err);
    return r.undef ? undefined : r.v;
  }

  // ConfigManager.<anything>(...args) -> Rust `config::call`.
  const ConfigManager = new Proxy({}, {
    get: (_, op) => (typeof op === "string" ? (...args) => rpc("config_call", { op, args }) : undefined),
  });

  const lang = (id, ph) => rpc("lang_query", { id, ph: ph || null });
  const LangLoader = {
    query: lang,
    queryJS: (id, ph) => lang(`js.${id}`, ph),
    queryEJS: (id, ph) => lang(`ejs.${id}`, ph),
    setupLanguage() {}, // done once at startup by the Rust side
    loadLanguage() {},
  };

  const ported = { configmanager: ConfigManager, langloader: LangLoader };

  window.require = function (name) {
    const key = name.replace(/^\.\/assets\/js\//, "").replace(/^\.\//, "");
    if (Object.prototype.hasOwnProperty.call(ported, key)) return ported[key];
    throw new Error(`require("${name}"): not ported to Rust yet`);
  };
  window.__rlsync = rpc;

  // Self-check in debug builds: prints to the app's stderr.
  try {
    rpc("log", { msg: `shim ready: resWidth=${ConfigManager.getGameWidth()} title=${LangLoader.queryEJS("app.title")}` });
  } catch (e) {
    rpc("log", { msg: `shim self-check FAILED: ${e}` });
  }

  // Load the Electron-era scripts in order, after `require` exists.
  const scripts = ["uicore", "uibinder"];
  (function next(i) {
    if (i >= scripts.length) return;
    const s = document.createElement("script");
    s.src = `./assets/js/scripts/${scripts[i]}.js`;
    s.onload = () => next(i + 1);
    s.onerror = () => rpc("log", { msg: `failed to load ${scripts[i]}.js` });
    document.body.appendChild(s);
  })(0);
})();
