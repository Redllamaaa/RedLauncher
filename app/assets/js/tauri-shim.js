// Tauri-only. Gives the renderer scripts (written for Electron's nodeIntegration) a `require`
// for what they use. Ported logic lives in Rust; everything here is a thin proxy over a
// synchronous request to `rlsync://` (see `rlsync` in src-tauri/src/lib.rs), so there is no second
// implementation of it in JS. Modules not ported yet fail loudly on require.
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
  const log = (msg) => { try { rpc("log", { msg }); } catch (_) { /* ignore */ } };
  window.addEventListener("error", (e) => log(`renderer error: ${e.message} @ ${e.filename}:${e.lineno}`));
  log("shim start");
  const proxy = (endpoint) => new Proxy({}, {
    get: (_, op) => (typeof op === "string" ? (...args) => rpc(endpoint, { op, args }) : undefined),
  });

  // ---- ported modules ----
  const ConfigManager = proxy("config_call");
  const lang = (id, ph) => rpc("lang_query", { id, ph: ph || null });
  const LangLoader = {
    query: lang,
    queryJS: (id, ph) => lang(`js.${id}`, ph),
    queryEJS: (id, ph) => lang(`ejs.${id}`, ph),
    setupLanguage() {}, // done once at startup by the Rust side
    loadLanguage() {},
  };
  // Same API as dropinmodutil.js; the functions that returned Promises still do.
  const dropin = proxy("dropin_call");
  const DropinModUtil = {
    validateDir: (...a) => dropin.validateDir(...a),
    scanForDropinMods: (...a) => dropin.scanForDropinMods(...a),
    addDropinMods: (files, dir) => dropin.addDropinMods(Array.from(files, (f) => ({ name: f.name, path: f.path })), dir),
    deleteDropinMod: async (...a) => {
      const res = dropin.deleteDropinMod(...a);
      if (!res.result) console.error("Error deleting drop-in mod.", res.error);
      return res.result;
    },
    toggleDropinMod: (...a) => new Promise((resolve, reject) => { try { resolve(dropin.toggleDropinMod(...a)); } catch (e) { reject(e); } }),
    isDropinModEnabled: (...a) => dropin.isDropinModEnabled(...a),
    scanForShaderpacks: (...a) => dropin.scanForShaderpacks(...a),
    getEnabledShaderpack: (...a) => dropin.getEnabledShaderpack(...a),
    setEnabledShaderpack: (...a) => dropin.setEnabledShaderpack(...a),
    addShaderpacks: (files, dir) => dropin.addShaderpacks(Array.from(files, (f) => ({ name: f.name, path: f.path })), dir),
  };

  // ---- Electron stand-ins ----
  const listeners = {};
  const ipcRenderer = {
    on(channel, fn) { (listeners[channel] ||= []).push(fn); return ipcRenderer; },
    once(channel, fn) { const w = (...a) => { ipcRenderer.removeListener(channel, w); fn(...a); }; return ipcRenderer.on(channel, w); },
    removeListener(channel, fn) { listeners[channel] = (listeners[channel] || []).filter((f) => f !== fn); return ipcRenderer; },
    send(channel, ...args) { log(`ipcRenderer.send(${channel}) not handled yet: ${JSON.stringify(args)}`); },
    async invoke(channel, ...args) {
      if (channel === "TRASH_ITEM") {
        const i = args[0].lastIndexOf("/");
        return dropin.deleteDropinMod(args[0].slice(0, i), args[0].slice(i + 1));
      }
      throw new Error(`ipcRenderer.invoke(${channel}) not handled yet`);
    },
  };
  const shell = {
    openExternal: async (url) => rpc("shell", { args: [url] }),
    openPath: async (p) => rpc("shell", { args: [p] }),
    beep() {},
  };
  const webFrame = { setZoomLevel() {}, setVisualZoomLevelLimits() {} };
  const clipboard = { writeText: (text) => navigator.clipboard && navigator.clipboard.writeText(text) };
  const win = proxy("window");
  const remote = {
    getCurrentWindow: () => ({
      close: () => win.close(),
      minimize: () => win.minimize(),
      maximize: () => win.maximize(),
      unmaximize: () => win.unmaximize(),
      isMaximized: () => win.isMaximized(),
      setProgressBar: (p) => win.setProgressBar(p),
      toggleDevTools: () => win.toggleDevTools(),
    }),
    getCurrentWebContents: () => ({ on() {} }),
    app: { getVersion: () => rpc("app", { op: "getVersion" }), getPath: () => "" },
    dialog: {
      showOpenDialog: async () => { log("dialog.showOpenDialog not ported yet"); return { canceled: true, filePaths: [] }; },
    },
  };
  const logger = (name) => {
    const f = (level) => (...a) => console[level](`[${name}]`, ...a);
    return { info: f("info"), warn: f("warn"), error: f("error"), debug: f("debug") };
  };

  // ---- Node globals the scripts touch ----
  const platformName = rpc("app", { op: "platform" });
  window.process = { platform: platformName === "macos" ? "darwin" : platformName === "windows" ? "win32" : platformName, arch: rpc("app", { op: "arch" }), env: {}, versions: {} };
  window.global = window;

  // jquery.js and ipcconstants.js are plain <script> tags before this file (the page CSP forbids
  // eval, and the views' own scripts run during parsing, so `require` must exist synchronously).
  // ipcconstants.js is a CommonJS file with no requires: tauri-pre.js gave it a temporary `exports`.
  const ipcconstants = window.exports;
  delete window.exports;
  const jquery = window.jQuery.noConflict(true); // scripts declare their own `const $`

  const ported = {
    configmanager: ConfigManager,
    langloader: LangLoader,
    dropinmodutil: DropinModUtil,
    ipcconstants,
    isdev: rpc("app", { op: "isDev" }),
    path: { join: (...parts) => rpc("path", { args: parts }) },
    jquery,
    electron: { ipcRenderer, shell, webFrame, clipboard },
    "@electron/remote": remote,
    "helios-core": { LoggerUtil: { getLogger: logger } },
  };

  window.require = function (name) {
    const key = name.replace(/^\.\/assets\/js\//, "").replace(/^\.\//, "");
    if (Object.prototype.hasOwnProperty.call(ported, key)) return ported[key];
    throw new Error(`require("${name}"): not ported to Rust yet`);
  };
  window.__rlsync = rpc;

  // Self-check in debug builds: prints to the app's stderr.
  try {
    rpc("log", { msg: `shim ready: resWidth=${ConfigManager.getGameWidth()} title=${LangLoader.queryEJS("app.title")} v${remote.app.getVersion()} ${window.process.platform}` });
  } catch (e) {
    log(`shim self-check FAILED: ${e}`);
  }

  // Random background per launch, as the Electron main process picked it. The shim runs from
  // <head>, so wait for <body> to exist (before uibinder reads it).
  const pickBackground = () => {
    const count = Number(document.body.dataset.bgCount) || 1;
    document.body.setAttribute("bkid", Math.floor(Math.random() * count));
  };
  if (document.body) pickBackground();
  else {
    const mo = new MutationObserver(() => { if (document.body) { mo.disconnect(); pickBackground(); } });
    mo.observe(document.documentElement, { childList: true });
  }
})();
