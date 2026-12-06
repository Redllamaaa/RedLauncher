// Records the behavior of app/assets/js/processbuilder.js (the Node original) into
// tests/fixtures/processbuilder_golden.json. Run from the repo root:
//   NODE_MODULES=<a node_modules with helios-core, adm-zip, fs-extra> node src-tauri/tests/record/processbuilder_golden.js
// Everything is local: temp directories, a stubbed ConfigManager and a stubbed child_process.spawn
// (the arguments it would be called with are what is recorded). The Rust test replays the same
// scenarios (tests/processbuilder_golden.rs) and must produce the same arguments and files.
//
// Scenario text may contain `{dir}` (the temp dir): both sides substitute it and map it back.
const fs = require('fs'), path = require('path'), os = require('os'), crypto = require('crypto')
const NM = process.env.NODE_MODULES || path.join(__dirname, '../../../node_modules')
process.env.NODE_PATH = NM
require('module')._initPaths()
const AdmZip = require('adm-zip')
const child_process = require('child_process')

const JS = path.join(__dirname, '../../../app/assets/js')
const cfgStub = { current: null }
const get = (f) => (...a) => f(cfgStub.current, ...a)
// ConfigManager is golden-tested on its own: here it only serves the scenario's values.
require.cache[require.resolve(JS + '/configmanager')] = { id: 'cm', filename: 'cm', loaded: true, exports: {
  getInstanceDirectory: get((c) => c.instanceDir), getCommonDirectory: get((c) => c.commonDir),
  getTempNativeFolder: () => 'natives', getModConfiguration: get((c) => ({ mods: c.modConfig })),
  getJavaExecutable: () => 'java', getLaunchDetached: () => false, getMaxRAM: get((c) => c.maxRAM), getMinRAM: get((c) => c.minRAM),
  getJVMOptions: get((c) => c.jvmOptions), getFullscreen: get((c) => c.fullscreen), getGameWidth: get((c) => c.width),
  getGameHeight: get((c) => c.height), getAutoConnect: get((c) => c.autoConnect),
} }
const { HeliosDistribution } = require('helios-core/common')
const ProcessBuilder = require(JS + '/processbuilder')

const realTmp = os.tmpdir()
const RANDOM = 'ab'.repeat(16)
crypto.pseudoRandomBytes = () => Buffer.alloc(16, 0xab)
let spawned = null
child_process.spawn = (cmd, args, opts) => {
  spawned = { args, cwd: opts.cwd }
  const s = { setEncoding() {}, on() {} }
  return { stdout: s, stderr: s, on() {}, unref() {} }
}
const setProcess = (k, v) => Object.defineProperty(process, k, { value: v, configurable: true })

// ---- the universe ------------------------------------------------------------------------------
const zip = (entries) => { const z = new AdmZip(); for (const [n, c] of Object.entries(entries)) z.addFile(n, Buffer.from(c)); return { b64: z.toBuffer().toString('base64') } }
const mod = (id, type, extra = {}) => ({ id, name: id, type, artifact: { size: 1, MD5: 'x', url: 'http://x/' + id }, ...extra })
const optional = (def) => ({ required: { value: false, def } })
const lib = (name, extra = {}) => ({ name, downloads: { artifact: { path: name.split(':')[0].replace(/\./g, '/') + '/' + name.split(':')[1] + '/' + name.split(':')[2] + '/' + name.split(':')[1] + '-' + name.split(':')[2] + '.jar' } }, ...extra })
const nativeLib = (name, extra = {}) => lib(name, extra)
const auth = { displayName: ' Steve ', uuid: ' 0123-4567 ', accessToken: 'tok-123', type: 'microsoft' }
const baseCfg = { maxRAM: '4G', minRAM: '2G', jvmOptions: ['-XX:+UseG1GC', '-Dfoo=bar'], fullscreen: false, width: 1280, height: 720, autoConnect: false, modConfig: {} }
const server = (mcv, modules, extra = {}) => ({ id: 'srv-1', name: 'S', minecraftVersion: mcv, address: 'play.example.com:25570', mainServer: true, autoconnect: true, modules, ...extra })

const natives112 = { 'org.lwjgl.lwjgl:lwjgl-platform:2.9.4': 1 }
const vanilla112 = {
  id: '1.12.2', assets: '1.12', type: 'release',
  libraries: [
    lib('com.google.guava:guava:17.0'), lib('org.apache.logging.log4j:log4j-api:2.0-beta9'),
    { name: 'org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209', natives: { linux: 'natives-linux', windows: 'natives-windows', osx: 'natives-osx' }, extract: { exclude: ['META-INF/'] },
      downloads: { classifiers: { 'natives-linux': { path: 'org/lwjgl/natives-linux.jar' }, 'natives-windows': { path: 'org/lwjgl/natives-windows.jar' }, 'natives-osx': { path: 'org/lwjgl/natives-osx.jar' } } } },
    lib('some:winonly:1', { rules: [{ action: 'allow', os: { name: 'windows' } }] }),
    lib('some:notosx:1', { rules: [{ action: 'allow' }, { action: 'disallow', os: { name: 'osx' } }] }),
  ],
}
const nativeFiles112 = { 'libraries/org/lwjgl/natives-linux.jar': zip({ 'liblwjgl.so': 'LINUX', 'META-INF/MANIFEST.MF': 'm', 'sub/dir.so': 'nested' }), 'libraries/org/lwjgl/natives-windows.jar': zip({ 'lwjgl.dll': 'WIN' }), 'libraries/org/lwjgl/natives-osx.jar': zip({ 'liblwjgl.dylib': 'MAC' }) }
const forge112 = {
  id: '1.12.2-forge-14.23.5.2860', mainClass: 'net.minecraft.launchwrapper.Launch',
  minecraftArguments: '--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name} --uuid ${auth_uuid} --accessToken ${auth_access_token} --userType ${user_type} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker --versionType Forge --userProperties ${user_properties} --nothing ${unknown_thing}',
}
const forge112Mods = [
  mod('net.minecraftforge:forge:1.12.2-14.23.5.2860', 'ForgeHosted', { subModules: [mod('org.ow2.asm:asm-all:5.2', 'Library'), mod('com.google.guava:guava:21.0', 'Library'), mod('x:nocp:1', 'Library', { classpath: false })] }),
  mod('1.12.2-forge-14.23.5.2860', 'VersionManifest'),
  mod('com.example:mod-a:1.0', 'ForgeMod', { subModules: [mod('com.example:mod-a-lib:1', 'Library')] }),
  mod('com.example:mod-b:2.0@jar', 'ForgeMod', optional(true)),
  mod('com.example:mod-c:3.0:dev', 'ForgeMod', optional(false)),
  mod('com.example:mod-d:4.0', 'ForgeMod', { ...optional(false), subModules: [mod('com.example:sub-1:1', 'ForgeMod'), mod('com.example:sub-2:1', 'ForgeMod', optional(true))] }),
  mod('options.txt', 'File', { artifact: { size: 1, MD5: 'x', url: 'x', path: 'options.txt' } }),
]

const vanilla116 = (extra = {}) => ({
  id: '1.16.5', assets: '1.16', type: 'release',
  arguments: {
    jvm: [
      { rules: [{ action: 'allow', os: { name: 'osx' } }], value: ['-XstartOnFirstThread'] },
      { rules: [{ action: 'allow', os: { name: 'windows' } }], value: '-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump' },
      { rules: [{ action: 'allow', os: { name: 'windows', version: '^10\\.' } }], value: ['-Dos.name=Windows 10', '-Dos.version=10.0'] },
      { rules: [{ action: 'allow', os: { arch: 'x86' } }], value: '-Xss1M' },
      '-Djava.library.path=${natives_directory}', '-Dminecraft.launcher.brand=${launcher_name}', '-Dminecraft.launcher.version=${launcher_version}', '-cp', '${classpath}',
    ],
    game: [
      '--username', '${auth_player_name}', '--version', '${version_name}', '--gameDir', '${game_directory}', '--assetsDir', '${assets_root}', '--assetIndex', '${assets_index_name}',
      '--uuid', '${auth_uuid}', '--accessToken', '${auth_access_token}', '--userType', '${user_type}', '--versionType', '${version_type}',
      { rules: [{ action: 'allow', features: { is_demo_user: true } }], value: '--demo' },
      { rules: [{ action: 'allow', features: { has_custom_resolution: true } }], value: ['--width', '${resolution_width}', '--height', '${resolution_height}'] },
      '--clientId', '${clientid}',
    ],
  },
  libraries: [lib('com.google.guava:guava:21.0'), lib('org.lwjgl:lwjgl:3.2.2'),
    { name: 'org.lwjgl:lwjgl:3.2.2', natives: { linux: 'natives-linux', windows: 'natives-windows', osx: 'natives-osx' }, downloads: { classifiers: { 'natives-linux': { path: 'org/lwjgl/l116.jar' }, 'natives-windows': { path: 'org/lwjgl/w116.jar' }, 'natives-osx': { path: 'org/lwjgl/o116.jar' } } } }],
  ...extra,
})
const files116 = { 'libraries/org/lwjgl/l116.jar': zip({ 'a.so': 'A' }), 'libraries/org/lwjgl/w116.jar': zip({ 'a.dll': 'A' }), 'libraries/org/lwjgl/o116.jar': zip({ 'a.dylib': 'A' }) }
const forge116 = {
  id: '1.16.5-forge-36.2.39', mainClass: 'cpw.mods.modlauncher.Launcher',
  arguments: { jvm: ['-DignoreList=bootstraplauncher,${version_name}.jar', '-DlibraryDirectory=${library_directory}', '-p', '${library_directory}/a.jar${classpath_separator}${library_directory}/b.jar'], game: ['--launchTarget', 'fmlclient', '--fml.forgeVersion', '36.2.39'] },
}
const forge116Mods = [
  mod('net.minecraftforge:forge:1.16.5-36.2.39:universal', 'ForgeHosted', { subModules: [mod('cpw.mods:modlauncher:8.1.3', 'Library')] }),
  mod('1.16.5-forge-36.2.39', 'VersionManifest'),
  mod('com.example:mod-a:1.0', 'ForgeMod'), mod('com.example:mod-b:2.0', 'ForgeMod', optional(true)),
]

const vanilla120 = () => ({
  id: '1.20.1', assets: '5', type: 'release',
  arguments: vanilla116().arguments,
  libraries: [lib('com.google.code.gson:gson:2.10'),
    lib('org.lwjgl:lwjgl:3.3.1'),
    lib('org.lwjgl:lwjgl:3.3.1:natives-linux', { downloads: { artifact: { path: 'org/lwjgl/lwjgl-3.3.1-natives-linux.jar' } }, rules: [{ action: 'allow', os: { name: 'linux' } }] }),
    lib('org.lwjgl:lwjgl:3.3.1:natives-linux-arm64', { downloads: { artifact: { path: 'org/lwjgl/lwjgl-3.3.1-natives-linux-arm64.jar' } }, rules: [{ action: 'allow', os: { name: 'linux' } }] }),
    lib('org.lwjgl:lwjgl:3.3.1:natives-windows', { downloads: { artifact: { path: 'org/lwjgl/lwjgl-3.3.1-natives-windows.jar' } }, extract: { exclude: ['bad'] }, rules: [{ action: 'allow', os: { name: 'windows' } }] }),
  ],
})
const files120 = {
  'libraries/org/lwjgl/lwjgl-3.3.1-natives-linux.jar': zip({ 'linux/x64/liblwjgl.so': 'X64', 'linux/x64/liblwjgl.so.sha1': 'h', 'META-INF/x': 'm', 'top.so': 'T' }),
  'libraries/org/lwjgl/lwjgl-3.3.1-natives-linux-arm64.jar': zip({ 'linux/arm64/liblwjgl.so': 'ARM' }),
  'libraries/org/lwjgl/lwjgl-3.3.1-natives-windows.jar': zip({ 'windows/x64/lwjgl.dll': 'W', 'windows/x64/bad.dll': 'B' }),
}
const neoforge120 = {
  id: 'neoforge-47.1.0', mainClass: 'cpw.mods.bootstraplauncher.BootstrapLauncher',
  arguments: { jvm: ['-DlibraryDirectory=${library_directory}'], game: ['--launchTarget', 'forgeclient'] },
}
const fabricManifest = { id: 'fabric-loader-0.15.7-1.20.1', mainClass: 'net.fabricmc.loader.impl.launch.knot.KnotClient', arguments: { jvm: ['-DFabricMcEmu= net.minecraft.client.main.Main '], game: [] } }
const fabricMods = (extra = []) => [
  mod('net.fabricmc:fabric-loader:0.15.7', 'Fabric', { subModules: [mod('net.fabricmc:intermediary:1.20.1', 'Library'), mod('org.ow2.asm:asm:9.6', 'Library')] }),
  mod('1.20.1-fabric', 'VersionManifest'),
  mod('net.fabricmc.fabric-api:fabric-api:0.92.0', 'FabricMod'),
  mod('com.example:fmod-b:1.0', 'FabricMod', optional(false)),
  mod('com.example:fmod-c:1.0', 'FabricMod', { ...optional(true), subModules: [mod('com.example:fmod-c-lib:1', 'FabricMod')] }),
  ...extra,
]
const llMods = (value) => [
  mod('net.minecraftforge:forge:1.7.10-10.13.4.1614', 'ForgeHosted'),
  mod('1.7.10-forge', 'VersionManifest'),
  mod('com.mumfrey:liteloader:1.7.10', 'LiteLoader', value === undefined ? {} : { ...optional(value), subModules: [mod('com.example:lite-sub:1', 'LiteMod')] }),
  mod('com.example:litemod:1.0', 'LiteMod'),
  mod('com.example:forgemod:1.0', 'ForgeMod'),
]

const S = (name, o) => ({ platform: 'linux', arch: 'x64', osRelease: '6.1.0', cfg: {}, launcherVersion: '1.2.3', files: {}, ...o, name })
const scenarios = [
  S('forge 1.12.2 FG2 linux', { mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: forge112, files: nativeFiles112, cfg: { modConfig: { 'com.example:mod-a': true, 'com.example:mod-b': false, 'com.example:mod-d': { value: true, mods: { 'com.example:sub-1': true, 'com.example:sub-2': false } } } } }),
  S('forge 1.12.2 windows fullscreen', { platform: 'win32', mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: forge112, files: nativeFiles112, cfg: { fullscreen: true, modConfig: { 'com.example:mod-a': true, 'com.example:mod-c': { value: true } } } }),
  S('forge 1.12.2 macos arm64', { platform: 'darwin', arch: 'arm64', mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: forge112, files: nativeFiles112, cfg: { modConfig: { 'com.example:mod-a': true, 'com.example:mod-c': true } } }),
  S('forge 1.12.2 old forge version (no absolute:)', { mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: { ...forge112, id: '1.12.2-forge1.12.2-14.23.3.2654' }, files: nativeFiles112, cfg: { modConfig: { 'com.example:mod-a': true } } }),
  S('forge 1.12.2 forge version equal to the minimum', { mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: { ...forge112, id: '1.12.2-forge-14.23.3.2655' }, files: nativeFiles112, cfg: { modConfig: { 'com.example:mod-a': true } } }),
  S('forge 1.7.10 with liteloader (required)', { mc: '1.7.10', modules: llMods(undefined), vanilla: { ...vanilla112, id: '1.7.10' }, modManifest: { ...forge112, id: '1.7.10-Forge10.13.4.1614-1.7.10' }, files: { ...nativeFiles112, 'libraries/com/mumfrey/liteloader/1.7.10/liteloader-1.7.10.jar': 'x' }, cfg: { modConfig: {} } }),
  S('forge 1.7.10 with liteloader (optional, enabled)', { mc: '1.7.10', modules: llMods(true), vanilla: { ...vanilla112, id: '1.7.10' }, modManifest: { ...forge112, id: '1.7.10-Forge10.13.4.1614-1.7.10' }, files: { ...nativeFiles112, 'libraries/com/mumfrey/liteloader/1.7.10/liteloader-1.7.10.jar': 'x' }, cfg: { modConfig: { 'com.mumfrey:liteloader': { value: true, mods: { 'com.example:lite-sub': true } } } } }),
  S('forge 1.7.10 with liteloader (optional, disabled by config)', { mc: '1.7.10', modules: llMods(true), vanilla: { ...vanilla112, id: '1.7.10' }, modManifest: { ...forge112, id: '1.7.10-Forge10.13.4.1614-1.7.10' }, files: { ...nativeFiles112, 'libraries/com/mumfrey/liteloader/1.7.10/liteloader-1.7.10.jar': 'x' }, cfg: { modConfig: { 'com.mumfrey:liteloader': false } } }),
  S('forge 1.7.10 liteloader jar missing', { mc: '1.7.10', modules: llMods(undefined), vanilla: { ...vanilla112, id: '1.7.10' }, modManifest: { ...forge112, id: '1.7.10-Forge10.13.4.1614-1.7.10' }, files: nativeFiles112, cfg: { modConfig: {} } }),
  S('forge 1.16.5 linux', { mc: '1.16.5', modules: forge116Mods, vanilla: vanilla116(), modManifest: forge116, files: files116, cfg: { modConfig: { 'com.example:mod-b': true } } }),
  S('forge 1.16.5 windows autoconnect', { platform: 'win32', osRelease: '10.0.19045', mc: '1.16.5', modules: forge116Mods, vanilla: vanilla116(), modManifest: forge116, files: files116, cfg: { autoConnect: true, modConfig: {} } }),
  S('forge 1.16.5 macos fullscreen', { platform: 'darwin', mc: '1.16.5', modules: forge116Mods, vanilla: vanilla116(), modManifest: forge116, files: files116, cfg: { fullscreen: true, modConfig: {} } }),
  S('forge 1.16.5 without mods', { mc: '1.16.5', modules: forge116Mods.slice(0, 2), vanilla: vanilla116(), modManifest: forge116, files: files116, cfg: { modConfig: {} } }),
  S('forge 1.20.1 linux x64 autoconnect quickplay', { mc: '1.20.1', modules: forge116Mods, vanilla: vanilla120(), modManifest: forge116, files: files120, cfg: { autoConnect: true, modConfig: {} } }),
  S('forge 1.20.1 linux arm64', { arch: 'arm64', mc: '1.20.1', modules: forge116Mods, vanilla: vanilla120(), modManifest: forge116, files: files120, cfg: { modConfig: {} } }),
  S('forge 1.20.1 windows (natives exclude)', { platform: 'win32', mc: '1.20.1', modules: forge116Mods, vanilla: vanilla120(), modManifest: forge116, files: files120, cfg: { modConfig: {} } }),
  S('neoforge 1.21 (client jar on classpath)', { mc: '1.21', modules: forge116Mods, vanilla: { ...vanilla120(), id: '1.21' }, modManifest: neoforge120, files: files120, cfg: { modConfig: {} } }),
  S('forge 1.17.1 (no client jar)', { mc: '1.17.1', modules: forge116Mods, vanilla: { ...vanilla120(), id: '1.17.1' }, modManifest: neoforge120, files: files120, cfg: { modConfig: {} } }),
  S('fabric 1.20.1 linux', { mc: '1.20.1', modules: fabricMods(), vanilla: vanilla120(), modManifest: fabricManifest, files: files120, cfg: { autoConnect: true, modConfig: { 'com.example:fmod-b': true, 'com.example:fmod-c': { value: true, mods: { 'com.example:fmod-c-lib': true } } } } }),
  S('fabric 1.20.1 windows fullscreen', { platform: 'win32', mc: '1.20.1', modules: fabricMods(), vanilla: vanilla120(), modManifest: fabricManifest, files: files120, cfg: { fullscreen: true, modConfig: { 'com.example:fmod-c': false } } }),
  S('fabric 1.20.1 no mods', { mc: '1.20.1', modules: fabricMods().slice(0, 2), vanilla: vanilla120(), modManifest: fabricManifest, files: files120, cfg: { modConfig: {} } }),
  S('fabric server without autoconnect flag', { mc: '1.20.1', modules: fabricMods(), vanilla: vanilla120(), modManifest: fabricManifest, files: files120, serverExtra: { autoconnect: false }, cfg: { autoConnect: true, modConfig: { 'com.example:fmod-c': { value: true, mods: {} } } } }),
  S('forge 1.12.2 without the natives zip (error)', { mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: forge112, files: {}, cfg: { modConfig: { 'com.example:mod-a': true } } }),
  S('optional mod missing from the mod config (error)', { mc: '1.12.2', modules: forge112Mods, vanilla: vanilla112, modManifest: forge112, files: nativeFiles112, cfg: { modConfig: null } }),
  S('submodule config missing (error)', { mc: '1.20.1', modules: fabricMods(), vanilla: vanilla120(), modManifest: fabricManifest, files: files120, cfg: { modConfig: { 'com.example:fmod-c': true } } }),
]

// ---- record --------------------------------------------------------------------------------------
const sub = (v, dir) => JSON.parse(JSON.stringify(v).split('{dir}').join(dir))
const walk = (d, out = {}, root = d) => { if (!fs.existsSync(d)) return out; for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) walk(p, out, root); else out[path.relative(root, p)] = fs.readFileSync(p, 'utf8') } return out }

async function run(s) {
  const dir = fs.mkdtempSync(path.join(realTmp, 'pbgold-'))
  try {
    const sc = sub(s, dir)
    for (const [rel, spec] of Object.entries(sc.files)) {
      const p = path.join(dir, 'common', rel)
      fs.mkdirSync(path.dirname(p), { recursive: true })
      fs.writeFileSync(p, typeof spec === 'string' ? spec : Buffer.from(spec.b64, 'base64'))
    }
    const cfg = { ...baseCfg, instanceDir: path.join(dir, 'instances'), commonDir: path.join(dir, 'common'), ...sc.cfg }
    cfgStub.current = cfg
    setProcess('platform', sc.platform); setProcess('arch', sc.arch)
    os.tmpdir = () => path.join(dir, 'tmp')
    os.release = Object.assign(() => sc.osRelease, { [Symbol.toPrimitive]: () => sc.osRelease })
    const raw = { version: '1', servers: [server(sc.mc, sc.modules, sc.serverExtra)] }
    const distro = new HeliosDistribution(JSON.parse(JSON.stringify(raw)), cfg.commonDir, cfg.instanceDir)
    const pb = new ProcessBuilder(distro.servers[0], JSON.parse(JSON.stringify(sc.vanilla)), JSON.parse(JSON.stringify(sc.modManifest)), sc.auth || auth, sc.launcherVersion)
    spawned = null
    let error = false
    try { pb.build() } catch (e) { error = true; if (process.env.DEBUG_PB) console.error('SCN', s.name, e.stack.split('\n').slice(0, 3).join(' / ')) }
    await new Promise((r) => setTimeout(r, 100)) // natives are written asynchronously
    const back = (v) => JSON.parse(JSON.stringify(v).split(dir).join('{dir}').split(path.resolve(JS, '..')).join('{assets}'))
    return {
      name: s.name, platform: sc.platform, arch: sc.arch, osRelease: sc.osRelease, launcherVersion: sc.launcherVersion, auth: sc.auth || auth,
      raw: s.modules && { version: '1', servers: [server(s.mc, s.modules, s.serverExtra)] }, vanilla: s.vanilla, modManifest: s.modManifest, files: s.files, cfg: { ...baseCfg, ...s.cfg },
      tempNativePath: '{dir}/tmp/natives/' + RANDOM,
      expect: error ? { error: true } : { args: back(spawned.args), cwd: back(spawned.cwd), game: back(walk(path.join(dir, 'instances', 'srv-1'))), natives: back(walk(path.join(dir, 'tmp'))) },
    }
  } finally { fs.rmSync(dir, { recursive: true, force: true }) }
}

;(async () => {
  const out = []
  for (const s of scenarios) out.push(await run(s))
  const dest = path.join(__dirname, '../fixtures/processbuilder_golden.json')
  fs.writeFileSync(dest, JSON.stringify({ scenarios: out }, null, 1) + '\n')
  console.log(out.map((o) => `${o.expect.error ? 'ERR' : 'ok '} ${o.name}`).join('\n'))
})()
