// Records the behavior of app/assets/js/forgepatcher.js (the Node original) into
// tests/fixtures/forgepatcher_golden.json. Run from the repo root:
//   NODE_MODULES=<a node_modules with helios-core, adm-zip, fs-extra> node src-tauri/tests/record/forgepatcher_golden.js
// Temp dirs, a stubbed ConfigManager and a stubbed child_process.spawn (what it is called with is
// what is recorded; the stub exits with the scripted code). The server module is duck-typed: helios-core
// 2.3.0 has no isForgeGradle3/processors, so scenarios supply them (`isForgeGradle3: undefined` = missing, as in production).
// `{dir}` in scenario text is the temp dir. Rust replays this in tests/forgepatcher_golden.rs.
const fs = require('fs'), path = require('path'), os = require('os')
const NM = process.env.NODE_MODULES || path.join(__dirname, '../../../node_modules')
process.env.NODE_PATH = NM
require('module')._initPaths()
const AdmZip = require('adm-zip')
const child_process = require('child_process')
const JS = path.join(__dirname, '../../../app/assets/js')
const cur = { cfg: null }
require.cache[require.resolve(JS + '/configmanager')] = { id: 'cm', filename: 'cm', loaded: true, exports: {
  getCommonDirectory: () => cur.cfg.commonDir, getJavaExecutable: () => cur.cfg.javaExecutable,
} }
const ForgePatcher = require(JS + '/forgepatcher')

let spawns = [], exits = [], onThrow = null
child_process.spawn = (cmd, args, opts) => {
  spawns.push({ cmd, args, cwd: opts.cwd ?? null })
  const code = exits.shift() ?? 0
  const s = { setEncoding() {}, on() {} }
  return { stdout: s, stderr: s, on(ev, fn) { if (ev === 'close') setImmediate(() => { try { fn(code) } catch (e) { onThrow(e) } }) } }
}

const zip = (entries) => { const z = new AdmZip(); for (const [n, c] of Object.entries(entries)) z.addFile(n, Buffer.from(c)); return { b64: z.toBuffer().toString('base64') } }
const mf = (text) => zip({ 'META-INF/MANIFEST.MF': text })
const J = 'Main-Class: net.minecraftforge.installertools.ConsoleTool\n'
const jars = (extra = {}) => ({
  'libraries/net/tool/proc/1/proc-1.jar': mf(J), 'libraries/net/tool/dep/2/dep-2.jar': zip({ a: 'x' }),
  'libraries/net/minecraftforge/forge/1.16.5-36.2.39/forge-1.16.5-36.2.39-client.lzma': 'x', ...extra,
})
const vars = { MAPPINGS: '[de.oceanlabs.mcp:mcp_config:1.16.5-20210115.111550:mappings@txt]', MC_SLIM: "'quoted.jar'", PATCHED: '[net.minecraftforge:forge:1.16.5-36.2.39:client]', ROOT: 'plain' }
const proc = (o = {}) => ({ jar: 'net.tool:proc:1', classpath: ['net.tool:dep:2'], args: ['--task', 'PROCESS', '--input', '[net.minecraftforge:forge:1.16.5-36.2.39:client]', '--output', '{MC_SLIM}', '--lib', '[net.tool:dep:2]', '--bin', '{BINPATCH}', '--side', '{SIDE}', '--mc', '{MINECRAFT_JAR}', '--unknown', '{NOPE}', '{MAPPINGS}'], outputs: { '{MC_SLIM}': "'abc'" }, ...o })
const forge = (o = {}) => ({ rawModule: { type: 'Forge', id: 'net.minecraftforge:forge:1.16.5-36.2.39', installerVariables: vars, clientPatch: { id: 'net.minecraftforge:forge:1.16.5-36.2.39:clientdata' }, ...o.raw }, isForgeGradle3: true, processors: [proc()], ...o.mod })
const srv = (modules) => ({ id: 'srv-1', minecraftVersion: '1.16.5', modules })
const JAVA = { 'bin/java': 'x' }
const S = (name, o) => ({ name, java: '{dir}/common/bin/java', ...o, files: { ...jars(), ...o.files } })

const scenarios = [
  S('forge gradle3, forge jar absent', { files: JAVA, server: srv([{ rawModule: { type: 'ForgeHosted', id: 'x:y:1' } }, forge()]) }),
  S('forge jar present', { files: { ...JAVA, 'libraries/net/minecraftforge/forge/1.16.5-36.2.39/forge-1.16.5-36.2.39.jar': 'x' }, server: srv([forge()]) }),
  S('no forge module', { files: JAVA, server: srv([{ rawModule: { type: 'Fabric', id: 'a:b:1' } }]) }),
  S('forge not gradle3', { files: JAVA, server: srv([forge({ mod: { isForgeGradle3: false } })]) }),
  S('forge without isForgeGradle3 (helios-core 2.3.0)', { files: JAVA, server: srv([forge({ mod: { isForgeGradle3: undefined } })]) }),
  S('javaw is mapped to java', { files: JAVA, java: '{dir}/common/bin/javaw', server: srv([forge()]) }),
  S('java missing', { files: {}, server: srv([forge()]) }),
  S('two processors, first fails', { files: JAVA, exits: [1], server: srv([forge({ mod: { processors: [proc(), proc()] } })]) }),
  S('two processors ok', { files: JAVA, server: srv([forge({ mod: { processors: [proc(), proc({ args: ['--out-jar', '{ROOT}/o.jar', '--input', 'plain', '--x', '[a:b:1]'], outputs: undefined })] } })]) }),
  S('no processors', { files: JAVA, server: srv([forge({ mod: { processors: [] } })]) }),
  S('second processor missing jar', { files: JAVA, server: srv([forge({ mod: { processors: [proc(), proc({ jar: 'net.tool:nope:1' })] } })]) }),
  S('manifest missing', { files: { ...JAVA, 'libraries/net/tool/proc/1/proc-1.jar': zip({ a: 'x' }) }, server: srv([forge()]) }),
  S('manifest without Main-Class', { files: { ...JAVA, 'libraries/net/tool/proc/1/proc-1.jar': mf('Manifest-Version: 1.0\r\n') }, server: srv([forge()]) }),
  S('Main-Class without colon', { files: { ...JAVA, 'libraries/net/tool/proc/1/proc-1.jar': mf('Main-Class\n') }, server: srv([forge()]) }),
  S('Main-Class with CRLF and more colons', { files: { ...JAVA, 'libraries/net/tool/proc/1/proc-1.jar': mf('Manifest-Version: 1.0\r\nMain-Class:  a.b.C:d \r\n') }, server: srv([forge()]) }),
  S('no clientPatch', { files: JAVA, server: srv([forge({ raw: { clientPatch: undefined } })]) }),
  S('no installerVariables', { files: JAVA, server: srv([forge({ raw: { installerVariables: undefined } })]) }),
  S('processor without classpath', { files: JAVA, server: srv([forge({ mod: { processors: [proc({ classpath: undefined })] } })]) }),
  S('bad maven id in variable', { files: JAVA, server: srv([forge({ raw: { installerVariables: { A: '[nope]' } } })]) }),
]

const walk = (d, out = {}, root = d) => { if (!fs.existsSync(d)) return out; for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) walk(p, out, root); else out[path.relative(root, p)] = fs.readFileSync(p, 'utf8') } return out }

async function run(s) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fpgold-'))
  try {
    const back = (v) => JSON.parse(JSON.stringify(v ?? null).split(dir).join('{dir}'))
    for (const [rel, spec] of Object.entries(s.files)) {
      const p = path.join(dir, 'common', rel)
      fs.mkdirSync(path.dirname(p), { recursive: true })
      fs.writeFileSync(p, typeof spec === 'string' ? spec : Buffer.from(spec.b64, 'base64'))
    }
    cur.cfg = { commonDir: path.join(dir, 'common'), javaExecutable: s.java.replace('{dir}', dir) }
    const hydrate = (m) => ({ ...m, rawModule: m.rawModule, isForgeGradle3: undefined, ...(m.isForgeGradle3 === undefined ? {} : { isForgeGradle3: () => m.isForgeGradle3 }) })
    const mkServer = () => ({ rawServer: { id: s.server.id, minecraftVersion: s.server.minecraftVersion }, modules: s.server.modules.map(hydrate) })
    const res = {}
    const guard = async (f) => { try { return { ok: await f() } } catch (e) { return { error: e.message } } }
    spawns = []; exits = [...(s.exits || [])]
    res.needs = await guard(() => new ForgePatcher(mkServer()).needsPatching())
    const thrown = new Promise((r) => { onThrow = (e) => r({ error: e.message }) })
    res.patch = await guard(async () => { const r = await Promise.race([new ForgePatcher(mkServer()).patch().then(() => ({ ok: null })), thrown]); if (r.error) throw new Error(r.error) })
    const raw = JSON.stringify({ name: s.name, files: s.files, java: s.java, server: s.server, exits: s.exits || [], expect: { ...res, spawns: spawns.map(back) } }, (k, v) => v)
    return JSON.parse(raw.split(dir).join('{dir}'))
  } finally { fs.rmSync(dir, { recursive: true, force: true }) }
}

;(async () => {
  const out = []
  for (const s of scenarios) out.push(await run(s))
  fs.writeFileSync(path.join(__dirname, '../fixtures/forgepatcher_golden.json'), JSON.stringify({ scenarios: out }, null, 1) + '\n')
  console.log(out.map((o) => `${o.name}: needs=${JSON.stringify(o.expect.needs)} patch=${JSON.stringify(o.expect.patch)} spawns=${o.expect.spawns.length}`).join('\n'))
})()
