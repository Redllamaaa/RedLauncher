// Tauri-only. The renderer's client for the Rust backend: `window.rl`. Ported logic lives in Rust;
// everything here is a thin proxy over a synchronous request to `rlsync://` (see `rlsync` in
// src-tauri/src/lib.rs), so there is no second implementation of it in JS.
(function () {
  const base = /Windows/.test(navigator.userAgent) ? "http://rlsync.localhost" : "rlsync://localhost";

  const configCache = new Map();
  // Rust-side calls other than these can change the config behind the cache's back (auth, mods save, java...).
  const dropCache = (endpoint) => { if (endpoint !== "config_call" && endpoint !== "lang_query" && endpoint !== "log") configCache.clear(); };

  function rpc(endpoint, body) {
    dropCache(endpoint);
    const x = new XMLHttpRequest();
    x.open("POST", `${base}/${endpoint}`, false); // synchronous on purpose
    x.setRequestHeader("Content-Type", "text/plain"); // avoids a CORS preflight
    x.send(JSON.stringify(body));
    const r = JSON.parse(x.responseText);
    if (r.err !== undefined) throw new TypeError(r.err);
    return r.undef ? undefined : r.v;
  }
  // For calls that touch the network or disk: asynchronous, so the UI does not freeze.
  async function rpcAsync(endpoint, body) {
    const res = await fetch(`${base}/${endpoint}`, { method: "POST", headers: { "Content-Type": "text/plain" }, body: JSON.stringify(body) });
    const r = await res.json();
    dropCache(endpoint); // also after: the call may have changed the config while it ran
    if (r.err !== undefined) throw new Error(r.err);
    return r.undef ? undefined : r.v;
  }
  const log = (msg) => { try { rpc("log", { msg }); } catch (_) { /* ignore */ } };
  window.addEventListener("error", (e) => log(`renderer error: ${e.message} @ ${e.filename}:${e.lineno}`));
  window.addEventListener("securitypolicyviolation", (e) => log(`CSP blocked ${e.violatedDirective}: ${e.blockedURI}`));
  window.addEventListener("unhandledrejection", (e) => log(`unhandled rejection: ${e.reason && e.reason.stack ? e.reason.stack.split("\n").slice(0, 4).join(" | ") : e.reason}`));
  log("rl start");
  const proxy = (endpoint) => new Proxy({}, {
    get: (_, op) => (typeof op === "string" ? (...args) => rpc(endpoint, { op, args }) : undefined),
  });
  // Each rpc is a blocking round trip. Config getters are answered from a cache that any non-getter call
  // (set*, add*, remove*, save, ...) clears; objects are cloned so callers cannot edit the cached copy.
  const configProxy = new Proxy({}, {
    get: (_, op) => {
      if (typeof op !== "string") return undefined;
      const isGetter = /^(get|is)[A-Z]/.test(op);
      return (...args) => {
        if (!isGetter) { configCache.clear(); return rpc("config_call", { op, args }); }
        const key = op + JSON.stringify(args);
        if (!configCache.has(key)) configCache.set(key, rpc("config_call", { op, args }));
        const v = configCache.get(key);
        return v !== null && typeof v === "object" ? structuredClone(v) : v;
      };
    },
  });

  // ---- ported modules ----
  const ConfigManager = configProxy;
  // java: running `java` and the JDK download/extract are async (`java_call`), the path helpers sync.
  const javaCall = (op) => (...args) => rpcAsync("java_call", { op, args });
  const javaGuard = {
    ...Object.fromEntries(["validateSelectedJvm", "discoverBestJvmInstallation", "latestOpenJDK", "extractJdk", "loadMojangLauncherData"].map((op) => [op, javaCall(op)])),
    ...Object.fromEntries(["javaExecFromRoot", "ensureJavaDirIsRoot", "isJavaExecPath"].map((op) => [op, (...args) => rpc("java_call", { op, args })])),
  };
  const langCache = new Map();
  const lang = (id, ph) => {
    const key = id + JSON.stringify(ph || null);
    if (!langCache.has(key)) langCache.set(key, rpc("lang_query", { id, ph: ph || null }));
    return langCache.get(key);
  };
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
    scanForResourcepacks: (...a) => dropin.scanForResourcepacks(...a),
    importFrom: (...a) => dropin.importFrom(...a),
    addShaderpacks: (files, dir) => dropin.addShaderpacks(Array.from(files, (f) => ({ name: f.name, path: f.path })), dir),
  };

  // ---- app, window, shell ----
  const win = proxy("window");
  const app = {
    getVersion: () => rpc("app", { op: "getVersion" }),
    platform: rpc("app", { op: "platform" }),
    arch: rpc("app", { op: "arch" }),
    isDev: rpc("app", { op: "isDev" }),
  };
  const shell = {
    openExternal: async (url) => rpc("shell", { op: "openExternal", args: [url] }),
    openPath: async (p) => rpc("shell", { op: "openPath", args: [p] }),
  };
  // The native open dialog (`/dialog`); the window argument is accepted for Electron's signature only.
  const dialog = {
    showOpenDialog: (_win, options) => rpcAsync("dialog", { args: [options] }),
  };
  const getLogger = (name) => {
    const f = (level) => (...a) => console[level](`[${name}]`, ...a);
    return { info: f("info"), warn: f("warn"), error: f("error"), debug: f("debug") };
  };

  // Azure app registration: https://github.com/dscalzi/HeliosLauncher/blob/master/docs/MicrosoftAuth.md
  const AZURE_CLIENT_ID = "193694a2-cacf-4a80-a008-6a8b8a358919";
  const REMOTE_DISTRO_URL = "https://raw.githubusercontent.com/Redllamaaa/RedLauncherOLD/master/app/assets/distribution.json";
  const MSFT_REPLY_TYPE = { SUCCESS: "MSFT_AUTH_REPLY_SUCCESS", ERROR: "MSFT_AUTH_REPLY_ERROR" };
  const MSFT_ERROR = { ALREADY_OPEN: "MSFT_AUTH_ERR_ALREADY_OPEN", NOT_FINISHED: "MSFT_AUTH_ERR_NOT_FINISHED" };

  // The Microsoft login/logout window (`msftwindow.rs`). The call resolves when the window is done; the
  // reply goes to the registered handler with the view arguments appended (kept here, not in Rust).
  const msftHandlers = {};
  const msftOpen = (op, args) => {
    const login = op === "login";
    rpcAsync("msft_window", { op, args: login ? [AZURE_CLIENT_ID] : args })
      .then((reply) => (login ? [...reply, ...(reply[0] === MSFT_REPLY_TYPE.SUCCESS ? [args[0]] : [args[1]])] : reply))
      .catch((err) => { log(`msft window failed: ${err}`); return [MSFT_REPLY_TYPE.ERROR, "MSFT_AUTH_ERR_UNKNOWN", ...(login ? [args[1]] : [])]; })
      .then((reply) => msftHandlers[op] && msftHandlers[op](...reply));
  };
  const msft = {
    MSFT_REPLY_TYPE, MSFT_ERROR,
    login: (viewOnSuccess, viewOnClose) => msftOpen("login", [viewOnSuccess, viewOnClose]),
    logout: (uuid, isLastAccount) => msftOpen("logout", [uuid, isLastAccount]),
    onLogin: (fn) => { msftHandlers.login = fn; },
    onLogout: (fn) => { msftHandlers.logout = fn; },
  };

  // The auto updater, on `tauri-plugin-updater` (`shell.rs`): check, then download at once (as
  // electron-updater's autoDownload did), then install and restart on "Install now".
  let updaterListener = () => {};
  const updater = {
    onNotification: (fn) => { updaterListener = fn; },
    action(action) {
      const emit = (...a) => setTimeout(() => updaterListener(...a), 0);
      const up = (op) => rpcAsync("updater", { op });
      switch (action) {
        case "initAutoUpdater": emit("ready"); break; // allowPrerelease is not supported (see `Updater::check`)
        case "checkForUpdate":
          emit("checking-for-update");
          up("check").then(async (info) => {
            if (!info) return emit("update-not-available", {});
            emit("update-available", info);
            await up("download");
            emit("update-downloaded", info);
          }).catch((err) => emit("realerror", { message: String(err) }));
          break;
        case "allowPrereleaseChange": break;
        case "installUpdateNow": up("install").catch((err) => emit("realerror", { message: String(err) })); break;
        default: log(`autoUpdateAction ${action} unknown`);
      }
    },
  };

  // `discordwrapper.js`: the activity is built and presence runs in Rust (`shell.rs`).
  const discordRpc = proxy("discord");
  const discord = {
    initRPC: (gen, serv, details) => discordRpc.init({ gen, serv, details }),
    updateDetails: (details) => discordRpc.updateDetails(details),
    shutdownRPC: () => discordRpc.shutdown(),
  };

  // jquery.js and helios-distribution-types' spec files are plain <script> tags before this file (the
  // page CSP forbids eval, and the views' own scripts run during parsing); the spec files fill `window.rlTypes`.
  const jquery = window.jQuery.noConflict(true); // scripts declare their own `const $`

  // ---- distribution, status and download clients ----
  const MavenUtil = proxy("maven_call");

  // DistroModel/Server/Module: the data comes from Rust (`distribution::build`); these
  // classes only add the lookup methods of the originals.
  class DistroModule {
    constructor(m) { Object.assign(this, m); this.subModules = m.subModules.map((x) => new DistroModule(x)); }
    getRequired() { return this.required; }
    getVersionlessMavenIdentifier() { const c = this.mavenComponents; return MavenUtil.mavenComponentsToVersionlessIdentifier(c.group, c.artifact, c.classifier); }
    hasSubModules() { return this.subModules.length > 0; }
  }
  class DistroServer {
    constructor(s) { Object.assign(this, s); this.modules = s.modules.map((x) => new DistroModule(x)); }
  }
  class DistroModel {
    constructor(rawDistribution, commonDir, instanceDir) {
      this._init(rpc("distro_call", { op: "build", args: [rawDistribution, commonDir, instanceDir] }));
    }
    static fromModel(model) { const d = Object.create(DistroModel.prototype); d._init(model); return d; }
    _init(model) {
      this.rawDistribution = model.rawDistribution;
      this.mainServerIndex = model.mainServerIndex;
      this.servers = model.servers.map((x) => new DistroServer(x));
      // In JS the server/module wrappers share the raw objects with `rawDistribution`: re-link.
      const relink = (mods, raws) => mods.forEach((m, i) => { m.rawModule = raws[i]; relink(m.subModules, raws[i].subModules || []); });
      this.servers.forEach((srv, i) => { srv.rawServer = this.rawDistribution.servers[i]; relink(srv.modules, srv.rawServer.modules); });
    }
    getMainServer() { return this.mainServerIndex < this.servers.length ? this.servers[this.mainServerIndex] : null; }
    getServerById(id) { return this.servers.find((x) => x.rawServer.id === id) || null; }
  }

  // DistributionAPI: loading, the disk cache and the fallbacks live in Rust (`distroapi.rs`). Like the
  // original it caches the loaded distribution, so repeat calls cost nothing.
  class DistributionAPI {
    constructor(launcherDirectory, commonDir, instanceDir, remoteUrl, devMode) { Object.assign(this, { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode }); }
    _call(op) {
      const { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode } = this;
      return rpcAsync("distro_api", { op, params: { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode } });
    }
    async _wrap(op) { const model = await this._call(op); this.distribution = model ? DistroModel.fromModel(model) : model; return this.distribution; }
    toggleDevMode(dev) { this.devMode = dev; }
    isDevMode() { return this.devMode; }
    async getDistribution() { return this.distribution !== undefined ? this.distribution : this._wrap("getDistribution"); }
    async getDistributionLocalLoadOnly() { return this.distribution !== undefined ? this.distribution : this._wrap("getDistributionLocalLoadOnly"); }
    async refreshDistributionOrFallback() { return this._wrap("refreshDistributionOrFallback"); }
  }

  // mojang: the status page and getServerStatus are ported (the auth calls are not).
  const MojangRestAPI = {
    status: (url) => rpcAsync("mojang_rest", { op: "status", args: url === undefined ? [] : [url] }),
    getDefaultStatuses: () => rpc("mojang_rest", { op: "getDefaultStatuses", args: [] }),
    statusToHex: (s) => rpc("mojang_rest", { op: "statusToHex", args: [s] }),
  };
  // dl (`dl/api.rs`). A call blocks in Rust until done; its progress arrives as `dl-progress` events meanwhile.
  const dlCall = (op, ...args) => rpcAsync("dl_call", { op, args });
  async function withProgress(call, onMessage) {
    const unlisten = await window.__TAURI__.event.listen("dl-progress", (e) => onMessage(e.payload));
    try { return await call(); } finally { unlisten(); }
  }
  const dlModule = {
    downloadFile: (url, path, onProgress) => withProgress(() => dlCall("downloadFile", url, path), (m) => onProgress && onProgress({ transferred: m.transferred })),
    // Launch's validate + download without starting the game. Returns the number of files that were fixed;
    // throws the repair's displayable error text if it fails.
    async repair(serverId, onPercent) {
      const fail = (r) => { if (r && r.error) throw new Error(r.error.displayable || r.error.errorMessage || "Repair failed"); };
      let invalid = 0;
      try {
        fail(await withProgress(
          () => dlCall("validate", ConfigManager.getCommonDirectory(), ConfigManager.getInstanceDirectory(), ConfigManager.getLauncherDirectory(), serverId, false),
          (m) => { if (m.response === "validateComplete") invalid = m.invalidCount; else if (m.response === "validateProgress" && onPercent) onPercent(m.percent / 2); },
        ));
        if (invalid > 0) {
          fail(await withProgress(() => dlCall("download"), (m) => { if (m.response === "downloadProgress" && onPercent) onPercent(50 + m.percent / 2); }));
        }
      } finally {
        await dlCall("destroy");
      }
      return invalid;
    },
  };

  // Launching (`processbuilder.rs`): Rust builds the arguments and
  // spawns Java; the child below is fed by draining the output Rust queued.
  const emitter = () => {
    const l = {};
    return {
      on(e, f) { (l[e] ||= []).push(f); return this; },
      removeListener(e, f) { l[e] = (l[e] || []).filter((x) => x !== f); return this; },
      emit(e, ...a) { (l[e] || []).slice().forEach((f) => f(...a)); },
    };
  };
  // The launch sequence runs in Rust (`launch.rs`); its progress arrives as `launch` events. `attach`
  // turns the spawned game into a child with stdout/stderr/close, fed by draining the output Rust queued.
  const launch = {
    start: (serverId) => rpcAsync("launch", { args: [serverId] }),
    onEvent: (f) => window.__TAURI__.event.listen("launch", (e) => f(e.payload)),
    attach(spawned) {
      const child = Object.assign(emitter(), { stdout: emitter(), stderr: emitter() });
      // Rust sends `game-output` when it has queued output; drains run one at a time so the order holds.
      let chain = Promise.resolve();
      const unlisten = window.__TAURI__.event.listen("game-output", (e) => { if (e.payload === spawned) chain = chain.then(drain); });
      const drain = async () => {
        for (const ev of await rpcAsync("processbuilder", { op: "drain", args: [spawned] })) {
          if (ev.stream) child[ev.stream].emit("data", ev.data);
          else { unlisten.then((f) => f()); child.emit("close", ev.close, null); }
        }
      };
      unlisten.then(() => { chain = chain.then(drain); }); // output queued before the listener existed
      return child;
    },
  };

  // `authmanager.rs`: every call settles as the original's promise did. The reply is `{ ok }` (null =
  // undefined), `{ displayable }` (thrown as the plain object the login views test with
  // `isDisplayableError`) or `{ error }` (a rejected Error).
  const AuthManager = Object.fromEntries(["addMicrosoftAccount", "removeMicrosoftAccount", "validateSelected"].map((op) => [op, async (...args) => {
    const r = await rpcAsync("authmanager", { op, args, clientId: AZURE_CLIENT_ID });
    if (r.displayable) throw r.displayable;
    if (r.error !== undefined) throw new Error(r.error);
    return r.ok ?? undefined;
  }]));

  const common = {
    validateLocalFile: (path, algo, hash) => dlCall("validateLocalFile", path, algo, hash ?? null),
    RestResponseStatus: { SUCCESS: 0, ERROR: 1 },
    isDisplayableError: (it) => typeof it == "object" && it != null && Object.prototype.hasOwnProperty.call(it, "title") && Object.prototype.hasOwnProperty.call(it, "desc"),
  };

  const DistroAPI = new DistributionAPI(ConfigManager.getLauncherDirectory(), ConfigManager.getCommonDirectory(), ConfigManager.getInstanceDirectory(), REMOTE_DISTRO_URL, false);

  window.rl = {
    mods: { view: (id) => rpc("mods_call", { op: "view", args: [id] }), save: (id, toggles) => rpc("mods_call", { op: "save", args: [id, toggles] }) },
    config: ConfigManager, auth: AuthManager, launch, lang: LangLoader, discord, dropin: DropinModUtil,
    DistroAPI, common, java: javaGuard, dl: dlModule, jquery, getLogger, shell, dialog, msft, updater,
    types: window.rlTypes,
    changelog: () => rpcAsync("changelog", {}),
    packChangelog: () => rpcAsync("pack_changelog", {}),
    mojang: { MojangRestAPI, getServerStatus: (protocol, hostname, port) => rpcAsync("server_status", { op: "getServerStatus", args: [protocol, hostname, port] }) },
    window: win, app, platform: app.platform, arch: app.arch, isDev: app.isDev,
    path: { join: (...parts) => rpc("path", { args: parts }) },
    os: proxy("os"), semver: proxy("semver"),
  };

  // Self-check in debug builds: prints to the app's stderr.
  try {
    rpc("log", { msg: `rl ready: resWidth=${ConfigManager.getGameWidth()} title=${LangLoader.queryEJS("app.title")} v${app.getVersion()} ${app.platform} events=${typeof window.__TAURI__?.event?.listen}` });
  } catch (e) {
    log(`rl self-check FAILED: ${e}`);
  }

  // What preloader.js did under Electron before the page ran: load (and cache) the distribution index and
  // pick a default server. `distributionReady` resolves with whether it loaded.
  // (The clean-up of the natives temp folder is not ported yet: it needs fs/os.)
  window.rl.distributionReady = new Promise((resolve) => {
    const onDistroLoad = (data) => {
      if (data != null && (ConfigManager.getSelectedServer() == null || data.getServerById(ConfigManager.getSelectedServer()) == null)) {
        ConfigManager.setSelectedServer(data.getMainServer().rawServer.id);
        ConfigManager.save();
      }
      resolve(data != null);
    };
    DistroAPI.getDistribution().then((d) => { log(`preload: distribution loaded: ${d ? d.servers.length + " servers" : d}`); onDistroLoad(d); }).catch((err) => { log(`Failed to load the distribution index: ${err}`); onDistroLoad(null); });
  });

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
