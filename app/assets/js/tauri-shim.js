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
  // For calls that touch the network or disk: asynchronous, so the UI does not freeze.
  async function rpcAsync(endpoint, body) {
    const res = await fetch(`${base}/${endpoint}`, { method: "POST", headers: { "Content-Type": "text/plain" }, body: JSON.stringify(body) });
    const r = await res.json();
    if (r.err !== undefined) throw new Error(r.err);
    return r.undef ? undefined : r.v;
  }
  const log = (msg) => { try { rpc("log", { msg }); } catch (_) { /* ignore */ } };
  window.addEventListener("error", (e) => log(`renderer error: ${e.message} @ ${e.filename}:${e.lineno}`));
  window.addEventListener("unhandledrejection", (e) => log(`unhandled rejection: ${e.reason && e.reason.stack ? e.reason.stack.split("\n").slice(0, 4).join(" | ") : e.reason}`));
  log("shim start");
  const proxy = (endpoint) => new Proxy({}, {
    get: (_, op) => (typeof op === "string" ? (...args) => rpc(endpoint, { op, args }) : undefined),
  });

  // ---- ported modules ----
  const ConfigManager = proxy("config_call");
  // helios-core/java: running `java` and the JDK download/extract are async (`java_call`), the path helpers sync.
  const javaCall = (op) => (...args) => rpcAsync("java_call", { op, args });
  const javaGuard = {
    ...Object.fromEntries(["validateSelectedJvm", "discoverBestJvmInstallation", "latestOpenJDK", "extractJdk", "loadMojangLauncherData"].map((op) => [op, javaCall(op)])),
    ...Object.fromEntries(["javaExecFromRoot", "ensureJavaDirIsRoot", "isJavaExecPath"].map((op) => [op, (...args) => rpc("java_call", { op, args })])),
  };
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
    send(channel, ...args) {
      // The main process relayed this one from the preloader back to the renderer.
      if (channel === "distributionIndexDone") { setTimeout(() => (listeners[channel] || []).forEach((fn) => fn({}, ...args)), 0); return; }
      if (channel === ipcconstants.MSFT_OPCODE.OPEN_LOGIN || channel === ipcconstants.MSFT_OPCODE.OPEN_LOGOUT) { msftWindow(channel, args); return; }
      if (channel === "autoUpdateAction") { autoUpdateAction(...args); return; }
      log(`ipcRenderer.send(${channel}) not handled yet: ${JSON.stringify(args)}`);
    },
    async invoke(channel, ...args) {
      if (channel === "TRASH_ITEM") return rpc("trash", { args });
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

  // The Microsoft login/logout window (`msftwindow.rs`). The call resolves when the window is done;
  // the reply goes to the listeners as the Electron main process sent it, with the view arguments
  // `index.js` appended (kept here, not in Rust).
  function msftWindow(channel, args) {
    const { MSFT_OPCODE, MSFT_REPLY_TYPE } = ipcconstants;
    const login = channel === MSFT_OPCODE.OPEN_LOGIN;
    const replyChannel = login ? MSFT_OPCODE.REPLY_LOGIN : MSFT_OPCODE.REPLY_LOGOUT;
    rpcAsync("msft_window", { op: login ? "login" : "logout", args: login ? [ipcconstants.AZURE_CLIENT_ID] : args })
      .then((reply) => (login ? [...reply, ...(reply[0] === MSFT_REPLY_TYPE.SUCCESS ? [args[0]] : [args[1]])] : reply))
      .catch((err) => { log(`msft window failed: ${err}`); return [MSFT_REPLY_TYPE.ERROR, "MSFT_AUTH_ERR_UNKNOWN", ...(login ? [args[1]] : [])]; })
      .then((reply) => (listeners[replyChannel] || []).forEach((fn) => fn({}, ...reply)));
  }

  // `index.js`'s auto updater: a GitHub release check (`updater.rs`). There is no in-place install:
  // "update-downloaded" is sent right after "update-available" so the UI offers its button, and
  // `installUpdateNow` opens the release page.
  let allowPrerelease = false, updateUrl;
  function autoUpdateAction(action, data) {
    const emit = (...a) => setTimeout(() => (listeners.autoUpdateNotification || []).forEach((fn) => fn({}, ...a)), 0);
    const version = () => rpc("app", { op: "getVersion" });
    switch (action) {
      case "initAutoUpdater": allowPrerelease = !!data; emit("ready"); break;
      case "checkForUpdate":
        emit("checking-for-update");
        rpcAsync("updater", { args: [version(), allowPrerelease] }).then((info) => {
          if (!info) return emit("update-not-available", {});
          updateUrl = info.url;
          emit("update-available", info);
          emit("update-downloaded", info);
        }).catch((err) => emit("realerror", { message: String(err) }));
        break;
      case "allowPrereleaseChange": allowPrerelease = !!data || !!rpc("semver", { op: "prerelease", args: [version()] })?.length; break;
      case "installUpdateNow": if (updateUrl) rpc("shell", { args: [updateUrl] }); break;
      default: log(`autoUpdateAction ${action} unknown`);
    }
  }

  // `discordwrapper.js`: the activity is built here as before, presence runs in Rust (`shell.rs`).
  let discordActivity;
  const discord = proxy("discord");
  const DiscordWrapper = {
    initRPC(gen, serv, initialDetails = LangLoader.queryJS("discord.waiting")) {
      discordActivity = {
        details: initialDetails,
        state: LangLoader.queryJS("discord.state", { shortId: serv.shortId }),
        largeImageKey: serv.largeImageKey,
        largeImageText: serv.largeImageText,
        smallImageKey: gen.smallImageKey,
        smallImageText: gen.smallImageText,
        startTimestamp: Date.now(),
        instance: false,
      };
      discord.init(discordActivity, gen.clientId);
    },
    updateDetails: (details) => discord.updateDetails(details),
    shutdownRPC: () => discord.shutdown(),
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
      this._init(rpc("distro_call", { op: "build", args: [rawDistribution, commonDir, instanceDir] }));
    }
    static fromModel(model) { const d = Object.create(HeliosDistribution.prototype); d._init(model); return d; }
    _init(model) {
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
  // DistributionAPI: loading, the disk cache and the fallbacks live in Rust (`distroapi.rs`). Like the
  // original it caches the loaded distribution, so repeat calls cost nothing.
  class DistributionAPI {
    constructor(launcherDirectory, commonDir, instanceDir, remoteUrl, devMode) { Object.assign(this, { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode }); }
    _call(op) {
      const { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode } = this;
      return rpcAsync("distro_api", { op, params: { launcherDirectory, commonDir, instanceDir, remoteUrl, devMode } });
    }
    async _wrap(op) { const model = await this._call(op); this.distribution = model ? HeliosDistribution.fromModel(model) : model; return this.distribution; }
    toggleDevMode(dev) { this.devMode = dev; }
    isDevMode() { return this.devMode; }
    async getDistribution() { return this.distribution !== undefined ? this.distribution : this._wrap("getDistribution"); }
    async getDistributionLocalLoadOnly() { return this.distribution !== undefined ? this.distribution : this._wrap("getDistributionLocalLoadOnly"); }
    async refreshDistributionOrFallback() { return this._wrap("refreshDistributionOrFallback"); }
  }

  // helios-core/mojang: the status page and getServerStatus are ported (the auth calls are not).
  const MojangRestAPI = {
    status: (url) => rpcAsync("mojang_rest", { op: "status", args: url === undefined ? [] : [url] }),
    getDefaultStatuses: () => rpc("mojang_rest", { op: "getDefaultStatuses", args: [] }),
    statusToHex: (s) => rpc("mojang_rest", { op: "statusToHex", args: [s] }),
  };
  const MojangErrorCode = Object.fromEntries(["ERROR_METHOD_NOT_ALLOWED", "ERROR_NOT_FOUND", "ERROR_USER_MIGRATED", "ERROR_INVALID_CREDENTIALS", "ERROR_RATELIMIT", "ERROR_INVALID_TOKEN", "ERROR_ACCESS_TOKEN_HAS_PROFILE", "ERROR_CREDENTIALS_MISSING", "ERROR_INVALID_SALT_VERSION", "ERROR_UNSUPPORTED_MEDIA_TYPE", "ERROR_GONE", "ERROR_UNREACHABLE", "ERROR_NOT_PAID", "UNKNOWN"].map((k, i) => [k, i]));
  // helios-core/dl (`dl/api.rs`). A call blocks in Rust until done; its progress messages are
  // drained every 100 ms meanwhile (there is no child process to send them over).
  const dlCall = (op, ...args) => rpcAsync("dl_call", { op, args });
  async function withProgress(call, onMessage) {
    const t = setInterval(async () => (await dlCall("drain")).forEach(onMessage), 100);
    try { return await call; } finally { clearInterval(t); (await dlCall("drain")).forEach(onMessage); }
  }
  class FullRepair {
    constructor(commonDirectory, instanceDirectory, launcherDirectory, serverId, devMode) { Object.assign(this, { commonDirectory, instanceDirectory, launcherDirectory, serverId, devMode }); }
    spawnReceiver() { this.childProcess = { on() {} }; } // no process: errors reject the calls
    destroyReceiver() { dlCall("destroy"); }
    // The receiver's `error` message (with `displayable`) is what the promise rejects with.
    async _run(call, onMessage) { const r = await withProgress(call, onMessage); if (r.error) throw r.error; }
    async verifyFiles(onProgress) {
      let invalid = 0;
      await this._run(dlCall("validate", this.commonDirectory, this.instanceDirectory, this.launcherDirectory, this.serverId, this.devMode), (m) => {
        if (m.response === "validateProgress") onProgress(m.percent);
        else if (m.response === "validateComplete") invalid = m.invalidCount;
      });
      return invalid;
    }
    download(onProgress) { return this._run(dlCall("download"), (m) => m.response === "downloadProgress" && onProgress(m.percent)); }
  }
  class MojangIndexProcessor {
    constructor(commonDir, version) { Object.assign(this, { commonDir, version }); }
    getVersionJson() { return dlCall("getVersionJson", this.commonDir, this.version); }
  }
  class DistributionIndexProcessor {
    constructor(commonDir, distribution, serverId) { Object.assign(this, { commonDir, distribution, serverId }); }
    loadModLoaderVersionJson() { return dlCall("loadModLoaderVersionJson", this.commonDir, this.distribution, this.serverId); }
  }
  const dlModule = {
    FullRepair, MojangIndexProcessor, DistributionIndexProcessor,
    downloadFile: (url, path, onProgress) => withProgress(dlCall("downloadFile", url, path), (m) => onProgress && onProgress({ transferred: m.transferred })),
  };

  // helios-core-free port of processbuilder.js (`processbuilder.rs`): Rust builds the arguments and
  // spawns Java; the child below is fed by polling the output Rust queued.
  const emitter = () => {
    const l = {};
    return {
      on(e, f) { (l[e] ||= []).push(f); return this; },
      removeListener(e, f) { l[e] = (l[e] || []).filter((x) => x !== f); return this; },
      emit(e, ...a) { (l[e] || []).slice().forEach((f) => f(...a)); },
    };
  };
  class ProcessBuilder {
    constructor(server, vanillaManifest, modManifest, authUser, launcherVersion) { Object.assign(this, { server, vanillaManifest, modManifest, authUser, launcherVersion }); }
    static getClasspathSeparator() { return window.process.platform === "win32" ? ";" : ":"; }
    build() {
      const id = this.server.rawServer.id, C = ConfigManager;
      const spawned = rpc("processbuilder", { op: "build", args: [{
        server: this.server, vanillaManifest: this.vanillaManifest, modManifest: this.modManifest, authUser: this.authUser, launcherVersion: this.launcherVersion,
        cfg: {
          instanceDir: C.getInstanceDirectory(), commonDir: C.getCommonDirectory(), modConfig: C.getModConfiguration(id).mods, maxRAM: C.getMaxRAM(id), minRAM: C.getMinRAM(id), jvmOptions: C.getJVMOptions(id),
          fullscreen: C.getFullscreen(), width: C.getGameWidth(), height: C.getGameHeight(), autoConnect: C.getAutoConnect(),
          tempNativeFolder: C.getTempNativeFolder(), javaExecutable: C.getJavaExecutable(id), detached: C.getLaunchDetached(),
        },
      }] });
      const child = Object.assign(emitter(), { stdout: emitter(), stderr: emitter() });
      const timer = setInterval(async () => {
        for (const ev of await rpcAsync("processbuilder", { op: "drain", args: [spawned] })) {
          if (ev.stream) child[ev.stream].emit("data", ev.data);
          else { clearInterval(timer); child.emit("close", ev.close, null); }
        }
      }, 200);
      return child;
    }
  }

  // helios-core-free port of forgepatcher.js (`forgepatcher.rs`); `patch` blocks until java is done.
  class ForgePatcher {
    constructor(serverModule) { this.serverModule = serverModule; }
    _call(op) {
      const id = this.serverModule.rawServer.id;
      return rpcAsync("forgepatcher", { op, args: [{ server: this.serverModule, cfg: { commonDir: ConfigManager.getCommonDirectory(), javaExecutable: ConfigManager.getJavaExecutable(id) } }] });
    }
    needsPatching() { return this._call("needsPatching"); }
    patch() { return this._call("patch"); }
  }

  // `authmanager.rs`: every call settles as the original's promise did. The reply is `{ ok }` (null =
  // undefined), `{ displayable }` (thrown as the plain object the login views test with
  // `isDisplayableError`) or `{ error }` (a rejected Error).
  const AuthManager = Object.fromEntries(["addMojangAccount", "addMicrosoftAccount", "removeMojangAccount", "removeMicrosoftAccount", "validateSelected"].map((op) => [op, async (...args) => {
    const r = await rpcAsync("authmanager", { op, args, clientId: ipcconstants.AZURE_CLIENT_ID });
    if (r.displayable) throw r.displayable;
    if (r.error !== undefined) throw new Error(r.error);
    return r.ok ?? undefined;
  }]));

  const heliosCommon = {
    validateLocalFile: (path, algo, hash) => dlCall("validateLocalFile", path, algo, hash ?? null),
    RestResponseStatus: { SUCCESS: 0, ERROR: 1 },
    isDisplayableError: (it) => typeof it == "object" && it != null && Object.prototype.hasOwnProperty.call(it, "title") && Object.prototype.hasOwnProperty.call(it, "desc"),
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
    authmanager: AuthManager,
    processbuilder: ProcessBuilder,
    forgepatcher: ForgePatcher,
    langloader: LangLoader,
    discordwrapper: DiscordWrapper,
    dropinmodutil: DropinModUtil,
    ipcconstants,
    isdev: rpc("app", { op: "isDev" }),
    path: { join: (...parts) => rpc("path", { args: parts }) },
    url: { URL: window.URL },
    os: proxy("os"),
    semver: proxy("semver"),
    jquery,
    electron: { ipcRenderer, shell, webFrame, clipboard },
    "@electron/remote": remote,
    "helios-core": { LoggerUtil: { getLogger: logger } },
    "helios-core/common": common,
    "helios-core/java": javaGuard,
    "helios-core/mojang": { MojangRestAPI, MojangErrorCode, getServerStatus: (protocol, hostname, port) => rpcAsync("server_status", { op: "getServerStatus", args: [protocol, hostname, port] }) },
    "helios-distribution-types": distributionTypes,
    // Node modules the not-yet-ported renderer code asks for.
    ...Object.fromEntries(["fs", "fs-extra", "child_process", "crypto", "adm-zip", "discord-rpc-patch", "toml", "lodash.merge"].map((n) => [n, stubModule(n)])),
    ...Object.fromEntries(["helios-core/microsoft"].map((n) => [n, stubModule(n)])),
    "helios-core/dl": dlModule,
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

  // What preloader.js did under Electron before the page ran: point the DistributionAPI at the data
  // directories, load (and cache) the distribution index, pick a default server, then announce it.
  // (The clean-up of the natives temp folder is not ported yet: it needs fs/os.)
  document.addEventListener("DOMContentLoaded", () => {
    const { DistroAPI } = window.require("./assets/js/distromanager");
    DistroAPI.commonDir = ConfigManager.getCommonDirectory();
    DistroAPI.instanceDir = ConfigManager.getInstanceDirectory();
    const onDistroLoad = (data) => {
      if (data != null && (ConfigManager.getSelectedServer() == null || data.getServerById(ConfigManager.getSelectedServer()) == null)) {
        ConfigManager.setSelectedServer(data.getMainServer().rawServer.id);
        ConfigManager.save();
      }
      ipcRenderer.send("distributionIndexDone", data != null);
    };
    log(`preload: DOMContentLoaded, readyState=${document.readyState}, listeners=${((listeners.distributionIndexDone) || []).length}`);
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
