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
  window.process = { platform: platformName, arch: rpc("app", { op: "arch" }), env: {}, versions: {} };
  window.global = window;

  // jquery.js, ipcconstants.js and helios-distribution-types' spec files are plain <script> tags
  // before this file (the page CSP forbids eval, and the views' own scripts run during parsing, so
  // `require` must exist synchronously). They are CommonJS files with no requires: tauri-pre.js
  // gave them a shared temporary `exports`, which is split here.
  const fileExports = window.exports;
  delete window.exports;
  const pick = (keys) => Object.fromEntries(keys.map((k) => [k, fileExports[k]]));
  const ipcconstants = pick(["AZURE_CLIENT_ID", "MSFT_OPCODE", "MSFT_REPLY_TYPE", "MSFT_ERROR", "SHELL_OPCODE"]);
  const distributionTypes = pick(["Type", "TypeMetadata", "JdkDistribution", "Platform", "Architecture"]);
  const jquery = window.jQuery.noConflict(true); // scripts declare their own `const $`

  // ---- helios-core, ported parts ----
  const MavenUtil = proxy("maven_call");
  const mojangUtils = proxy("mojang_call");

  // HeliosDistribution/Server/Module: the data comes from Rust (`distribution::build`); these
  // classes only add the lookup methods of the originals.
  class HeliosModule {
    constructor(m) { Object.assign(this, m); this.subModules = m.subModules.map((x) => new HeliosModule(x)); }
    hasMavenComponents() { return this.mavenComponents != null; }
    getMavenComponents() { return this.mavenComponents; }
    getRequired() { return this.required; }
    getPath() { return this.localPath; }
    getMavenIdentifier() { const c = this.mavenComponents; return MavenUtil.mavenComponentsToIdentifier(c.group, c.artifact, c.version, c.classifier, c.extension); }
    getExtensionlessMavenIdentifier() { const c = this.mavenComponents; return MavenUtil.mavenComponentsToExtensionlessIdentifier(c.group, c.artifact, c.version, c.classifier); }
    getVersionlessMavenIdentifier() { const c = this.mavenComponents; return MavenUtil.mavenComponentsToVersionlessIdentifier(c.group, c.artifact, c.classifier); }
    hasSubModules() { return this.subModules.length > 0; }
  }
  class HeliosServer {
    constructor(s) { Object.assign(this, s); this.modules = s.modules.map((x) => new HeliosModule(x)); }
  }
  class HeliosDistribution {
    constructor(rawDistribution, commonDir, instanceDir) {
      const model = rpc("distro_call", { op: "build", args: [rawDistribution, commonDir, instanceDir] });
      this.rawDistribution = model.rawDistribution;
      this.mainServerIndex = model.mainServerIndex;
      this.servers = model.servers.map((x) => new HeliosServer(x));
      // In JS the server/module wrappers share the raw objects with `rawDistribution`: re-link.
      const relink = (mods, raws) => mods.forEach((m, i) => { m.rawModule = raws[i]; relink(m.subModules, raws[i].subModules || []); });
      this.servers.forEach((srv, i) => { srv.rawServer = this.rawDistribution.servers[i]; relink(srv.modules, srv.rawServer.modules); });
    }
    getMainServer() { return this.mainServerIndex < this.servers.length ? this.servers[this.mainServerIndex] : null; }
    getServerById(id) { return this.servers.find((x) => x.rawServer.id === id) || null; }
  }

  // ---- not ported yet: fail loudly when used, not when required ----
  const notPorted = (what) => new Proxy(function () {}, {
    apply() { throw new Error(`${what} is not ported to Rust yet`); },
    construct() { throw new Error(`${what} is not ported to Rust yet`); },
    get(_, k) {
      if (typeof k !== "string" || ["then", "prototype", "name", "length", "toJSON", "constructor"].includes(k)) return undefined;
      throw new Error(`${what}.${k} is not ported to Rust yet`);
    },
  });
  const stubModule = (name) => new Proxy({}, { get: (_, k) => (typeof k === "string" && k !== "then" ? notPorted(`${name}.${k}`) : undefined) });
  // DistributionAPI: fetching and caching the index is next; only its trivial state is real.
  class DistributionAPI {
    constructor(launcherDirectory, commonDir, instanceDir, remoteUrl, devMode) { Object.assign(this, { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode }); }
    toggleDevMode(dev) { this.devMode = dev; }
    isDevMode() { return this.devMode; }
    async getDistribution() { throw new Error("DistributionAPI.getDistribution is not ported to Rust yet"); }
    async refreshDistributionOrFallback() { throw new Error("DistributionAPI.refreshDistributionOrFallback is not ported to Rust yet"); }
  }

  const heliosCommon = {
    MavenUtil, HeliosDistribution, HeliosServer, HeliosModule, DistributionAPI,
    getMojangOS: (...a) => mojangUtils.getMojangOS(...a),
    validateLibraryRules: (...a) => mojangUtils.validateLibraryRules(...a),
    validateLibraryNatives: (...a) => mojangUtils.validateLibraryNatives(...a),
    isLibraryCompatible: (...a) => mojangUtils.isLibraryCompatible(...a),
    mcVersionAtLeast: (...a) => mojangUtils.mcVersionAtLeast(...a),
  };
  // Anything else `helios-core/common` exports (getLibraryDir, getVersionJarPath, RestResponseStatus,
  // FileUtils, ...) is not ported yet.
  const common = new Proxy(heliosCommon, { get: (t, k) => (k in t ? t[k] : typeof k === "string" && k !== "then" ? notPorted(`helios-core/common.${k}`) : undefined) });

  const ported = {
    configmanager: ConfigManager,
    langloader: LangLoader,
    dropinmodutil: DropinModUtil,
    ipcconstants,
    isdev: rpc("app", { op: "isDev" }),
    path: { join: (...parts) => rpc("path", { args: parts }) },
    url: { URL: window.URL },
    jquery,
    electron: { ipcRenderer, shell, webFrame, clipboard },
    "@electron/remote": remote,
    "helios-core": { LoggerUtil: { getLogger: logger } },
    "helios-core/common": common,
    "helios-distribution-types": distributionTypes,
    // Node modules the not-yet-ported renderer code asks for.
    ...Object.fromEntries(["fs", "fs-extra", "os", "child_process", "crypto", "adm-zip", "semver", "discord-rpc-patch", "toml", "lodash.merge"].map((n) => [n, stubModule(n)])),
    ...Object.fromEntries(["helios-core/mojang", "helios-core/microsoft", "helios-core/dl", "helios-core/java"].map((n) => [n, stubModule(n)])),
  };

  // The app's own CommonJS modules that are not ported yet are wrapped at build time into
  // `__rlDefine(name, factory)` calls (assets/js/cjs-bundle.js; no eval) and run on first require.
  const factories = {};
  const loaded = {};
  window.__rlDefine = (name, factory) => { factories[name] = factory; };

  window.require = function (name) {
    const key = name.replace(/^\.\/assets\/js\//, "").replace(/^\.\//, "");
    if (Object.prototype.hasOwnProperty.call(ported, key)) return ported[key];
    if (Object.prototype.hasOwnProperty.call(loaded, key)) return loaded[key].exports;
    if (Object.prototype.hasOwnProperty.call(factories, key)) {
      const module = { exports: {} };
      loaded[key] = module; // before running, so circular requires see the partial exports
      factories[key].call(module.exports, module.exports, window.require, module, "");
      return module.exports;
    }
    throw new Error(`require("${name}"): not ported to Rust yet`);
  };
  window.__rlsync = rpc;

  // Self-check in debug builds: prints to the app's stderr.
  try {
    rpc("log", { msg: `shim ready: resWidth=${ConfigManager.getGameWidth()} title=${LangLoader.queryEJS("app.title")} v${remote.app.getVersion()} ${window.process.platform}` });
  } catch (e) {
    log(`shim self-check FAILED: ${e}`);
  }

  // Debug builds only (the log endpoint is a no-op in release): what the page looks like a moment
  // after startup, since there is no devtools-free way to see it from the terminal.
  setTimeout(() => {
    const visible = [...document.querySelectorAll("#main > div, #main > *")].filter((e) => getComputedStyle(e).display !== "none").map((e) => e.id || e.tagName);
    const view = (() => { try { return currentView; } catch (_) { return "(unset)"; } })();
    log(`page state: currentView=${view} visible=[${visible}] bg=${document.body.style.backgroundImage || "-"} overlay=${getComputedStyle(document.getElementById("overlayContainer") || document.body).display}`);
  }, 4000);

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
