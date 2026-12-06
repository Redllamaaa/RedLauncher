// Records the behavior of helios-core/dl (the Node original) into tests/fixtures/dl_golden.json.
// Run from the repo root: node src-tauri/tests/record/dl_golden.js
// Everything is local: a scripted mock HTTP server plus temp directories. The Rust tests replay
// the same scenarios (tests/dl_golden.rs) and must produce the same results.
//
// Scenario text may contain `{base}` (server URL) and `{dir}` (temp dir): both sides substitute
// them and map them back in results. `{sha1:/path}` is the sha1 of the (substituted) body the
// server returns for that path. A file spec `{from:"/path"}` is that body.
const http = require('http'), fs = require('fs'), path = require('path'), os = require('os'), crypto = require('crypto')
const AdmZip = require('adm-zip')
const D = path.join(__dirname, '../../../node_modules/helios-core/dist')
const NodeUtil = require(D + '/util/NodeUtil')
const { MojangIndexProcessor } = require(D + '/dl/mojang/MojangIndexProcessor')
const { DistributionIndexProcessor } = require(D + '/dl/distribution/DistributionIndexProcessor')
const { downloadFile, downloadQueue } = require(D + '/dl/DownloadEngine')
const { FullRepairReceiver } = require(D + '/dl/receivers/FullRepairReceiver')
const { validateLocalFile } = require(D + '/common/util/FileUtils')
const { HeliosDistribution } = require(D + '/common/distribution/DistributionFactory')

// Downloads that outlive a failed queue reject later: the original only logs those (ReceiverExecutor).
process.on('unhandledRejection', () => {})

let sleeps = 0
NodeUtil.sleep = () => { sleeps++; return Promise.resolve() } // the download retry wait

const sha1 = (b) => crypto.createHash('sha1').update(b).digest('hex')
const md5 = (b) => crypto.createHash('md5').update(b).digest('hex')
const sha256 = (b) => crypto.createHash('sha256').update(b).digest('hex')
const b64 = (s) => ({ b64: Buffer.from(s).toString('base64') })

// ---- the scripted server -------------------------------------------------------------------
// script: { "/path": [resp, ...] }; the n-th request to a path gets the n-th response, the last repeats.
// `hide` lists paths dropped from the server after local files were built from them.
// resp: { status, body: string | {b64}, truncate?, headers? }; unknown paths are 404.
// Substitute {base}, {dir}, then {sha1:/path} tokens.
function prepare(scn, base, dir) {
  const s = JSON.parse(JSON.stringify(scn).split('{base}').join(base).split('{dir}').join(dir))
  const bodies = () => Object.fromEntries(Object.entries(s.server || {}).map(([p, l]) => [p, l[0].body]))
  for (let pass = 0; pass < 5; pass++) {
    const b = bodies()
    const text = (x) => typeof x === 'string' ? x : x && x.b64 ? Buffer.from(x.b64, 'base64') : ''
    const re = /\{sha1:([^}]+)\}/g
    const fix = (str) => str.replace(re, (m, p) => { const t = text(b[p]); return typeof t === 'string' && t.includes('{sha1:') ? m : sha1(t) })
    for (const l of Object.values(s.server || {})) for (const r of l) if (typeof r.body === 'string') r.body = fix(r.body)
    for (const [k, v] of Object.entries(s.files || {})) if (typeof v === 'string') s.files[k] = fix(v)
  }
  return s
}

function materialize(dir, s) {
  for (const [rel, spec] of Object.entries(s.files || {})) {
    const p = path.join(dir, rel)
    fs.mkdirSync(path.dirname(p), { recursive: true })
    const body = spec.from ? (s.server[spec.from][0].body) : spec
    fs.writeFileSync(p, typeof body === 'string' ? body : Buffer.from(body.b64, 'base64'))
  }
}

function listFiles(dir) {
  const out = {}
  const walk = (d) => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { const p = path.join(d, e.name); if (e.isDirectory()) walk(p); else { const buf = fs.readFileSync(p); const t = buf.toString('utf8'); out[path.relative(dir, p)] = Buffer.from(t).equals(buf) ? t : 'b64:' + buf.toString('base64') } } }
  walk(dir)
  return Object.fromEntries(Object.keys(out).sort().map((k) => [k, out[k]]))
}

const norm = (v, base, dir) => JSON.parse(JSON.stringify(v === undefined ? null : v).split(base).join('{base}').split(dir).join('{dir}'))
const errOf = (e) => ({ name: e.constructor.name, message: e.message, code: e.code ?? null, status: e.response?.statusCode ?? null })

// ---- the universe ---------------------------------------------------------------------------
const assetContents = { 'icons/a.png': 'AAAA', 'sounds/b.ogg': 'BBBBBB', 'lang/c.json': '{"c":1}' }
const objects = Object.fromEntries(Object.entries(assetContents).map(([k, c]) => [k, { hash: sha1(c), size: c.length }]))
const assetIndexBody = JSON.stringify({ objects })
const jar = (n) => `jar-${n}`
const art = (p, c) => ({ path: p, sha1: sha1(c), size: c.length, url: `{base}/lib/${p}` })
const logXml = '<Configuration/>'
const versionJson = (id = '1.20.1') => JSON.stringify({
  id, assetIndex: { id: '12', sha1: sha1(assetIndexBody), size: assetIndexBody.length, totalSize: 1, url: '{base}/idx/12.json' },
  downloads: { client: { sha1: sha1(jar('client')), size: jar('client').length, url: '{base}/client.jar' } },
  libraries: [
    { name: 'a:lib1:1', downloads: { artifact: art('a/lib1/1/lib1-1.jar', jar('lib1')) } },
    { name: 'b:win:1', rules: [{ action: 'allow', os: { name: 'windows' } }], downloads: { artifact: art('b/win/1/win-1.jar', jar('win')) } },
    { name: 'c:nolinux:1', rules: [{ action: 'disallow', os: { name: 'linux' } }], downloads: { artifact: art('c/nolinux/1/nolinux-1.jar', jar('nolinux')) } },
    { name: 'd:nat:1', natives: { linux: 'natives-linux', windows: 'natives-windows' }, downloads: { classifiers: { 'natives-linux': art('d/nat/1/nat-1-natives-linux.jar', jar('nat')) } } },
    { name: 'e:nat64:1', natives: { linux: 'natives-linux-${arch}' }, downloads: { classifiers: { 'natives-linux-64': art('e/nat64/1/nat64-1-natives-linux-64.jar', jar('nat64')) } } },
    { name: 'f:osx:1', natives: { osx: 'natives-osx' }, downloads: { classifiers: { 'natives-osx': art('f/osx/1/osx-1.jar', jar('osx')) } } },
  ],
  logging: { client: { file: { id: 'client-1.12.xml', sha1: sha1(logXml), size: logXml.length, url: '{base}/log/client-1.12.xml' } } },
})
const ok = (body) => [{ status: 200, body }]
const mojangServer = (over = {}) => ({
  '/manifest.json': ok(JSON.stringify({ versions: [{ id: '1.20.1', url: '{base}/v/1.20.1.json', sha1: '{sha1:/v/1.20.1.json}' }, { id: '1.19', url: '{base}/v/1.19.json', sha1: '0000' }] })),
  '/v/1.20.1.json': ok(versionJson()),
  '/idx/12.json': ok(assetIndexBody),
  ...Object.fromEntries(Object.entries(assetContents).map(([k, c]) => [`/assets/${sha1(c).slice(0, 2)}/${sha1(c)}`, ok(c)])),
  '/client.jar': ok(jar('client')),
  '/lib/a/lib1/1/lib1-1.jar': ok(jar('lib1')),
  '/lib/d/nat/1/nat-1-natives-linux.jar': ok(jar('nat')),
  '/lib/e/nat64/1/nat64-1-natives-linux-64.jar': ok(jar('nat64')),
  '/log/client-1.12.xml': ok(logXml),
  ...over,
})
const objPath = (k) => `common/assets/objects/${sha1(assetContents[k]).slice(0, 2)}/${sha1(assetContents[k])}`
const goodLocal = { 'common/versions/1.20.1/1.20.1.json': { from: '/v/1.20.1.json' }, 'common/assets/indexes/12.json': { from: '/idx/12.json' } }

const scenarios = []
const add = (s) => scenarios.push(s)

// ---- fileutil: validateLocalFile ------------------------------------------------------------
add({
  name: 'validateLocalFile', kind: 'fileutil',
  files: { 'f/hello.txt': 'hello', 'f/empty.txt': '' },
  cases: [
    ['f/hello.txt', 'sha1', sha1('hello')], ['f/hello.txt', 'md5', md5('hello')], ['f/hello.txt', 'sha256', sha256('hello')],
    ['f/hello.txt', 'sha1', sha1('hellO')], ['f/hello.txt', 'md5', sha1('hello')], ['f/hello.txt', 'sha1', sha1('hello').toUpperCase()],
    ['f/hello.txt', 'sha1', null], ['f/missing.txt', 'sha1', sha1('hello')], ['f/missing.txt', 'sha1', null],
    ['f/empty.txt', 'sha1', sha1('')], ['f/empty.txt', 'md5', null], ['f', 'sha1', null], ['f', 'sha1', sha1('hello')],
  ],
})

// ---- mojang index processor ------------------------------------------------------------------
const mj = (name, o) => add({ kind: 'mojang', name, version: '1.20.1', ops: ['init', 'validate'], files: {}, server: mojangServer(), ...o })
mj('mojang fresh install')
mj('mojang warm: local json valid, assets partly present', {
  files: { ...goodLocal, [objPath('icons/a.png')]: 'AAAA', [objPath('sounds/b.ogg')]: 'corrupt', 'common/libraries/a/lib1/1/lib1-1.jar': jar('lib1'), 'common/versions/1.20.1/1.20.1.jar': jar('client'), 'common/assets/log_configs/client-1.12.xml': logXml },
  hide: ['/v/1.20.1.json', '/idx/12.json'],
})
mj('mojang local version json has wrong hash -> refetch', { files: { 'common/versions/1.20.1/1.20.1.json': '{"id":"stale"}', 'common/assets/indexes/12.json': { from: '/idx/12.json' } } })
mj('mojang manifest down, local json present (offline)', { files: goodLocal, server: mojangServer({ '/manifest.json': undefined }) })
mj('mojang manifest down, no local json', { server: mojangServer({ '/manifest.json': undefined }) })
mj('mojang manifest down, local version json but asset index missing', { files: { 'common/versions/1.20.1/1.20.1.json': { from: '/v/1.20.1.json' } }, server: mojangServer({ '/manifest.json': undefined, '/idx/12.json': undefined }) })
mj('mojang version not in manifest', { version: '1.99' })
mj('mojang version json url 404', { server: mojangServer({ '/v/1.20.1.json': undefined }) })
mj('mojang asset index url 404', { server: mojangServer({ '/idx/12.json': undefined }) })
mj('mojang local version json matches hash but is not JSON', {
  files: { 'common/versions/1.19/1.19.json': 'not json' }, version: '1.19',
  server: mojangServer({ '/manifest.json': ok(JSON.stringify({ versions: [{ id: '1.19', url: '{base}/v/1.19.json', sha1: sha1('not json') }] })) }),
})
mj('mojang manifest 500 once then ok (got retry)', { server: mojangServer({ '/manifest.json': [{ status: 500, body: '' }, ...mojangServer()['/manifest.json']] }) })
mj('mojang manifest 500 always (3 attempts) falls back to local', { files: goodLocal, server: mojangServer({ '/manifest.json': [{ status: 500, body: '' }] }) })
mj('mojang manifest 404 is not retried', { files: goodLocal, server: mojangServer({ '/manifest.json': [{ status: 404, body: '' }] }) })
mj('mojang manifest not JSON', { files: goodLocal, server: mojangServer({ '/manifest.json': ok('<html>') }) })
mj('mojang getVersionJson without init', { ops: ['getVersionJson'] })
mj('mojang getVersionJson offline without local', { ops: ['getVersionJson'], server: mojangServer({ '/manifest.json': undefined }) })

// ---- distribution index processor ------------------------------------------------------------
const mod = (id, type, content, extra = {}) => ({ id, name: id, type, artifact: { size: content.length, MD5: md5(content), url: `{base}/mods/${encodeURIComponent(id)}` }, ...extra })
const forgeJarWithVersionJson = (() => { const z = new AdmZip(); z.addFile('version.json', Buffer.from(JSON.stringify({ id: '1.12.2-forge-14.23.5.2860', libs: [1] }))); z.addFile('other.txt', Buffer.from('x')); z.getEntries().forEach((e) => { e.header.time = new Date(2020, 0, 1) }); return z.toBuffer() })()
const forgeZipB64 = forgeJarWithVersionJson.toString('base64')
const distroRaw = (mods, mc = '1.20.1') => ({ version: '1.0.0', rss: 'x', servers: [{ id: 'srv', name: 'S', description: 'd', icon: 'i', version: '1.0.0', address: 'localhost:25565', minecraftVersion: mc, mainServer: true, autoconnect: false, modules: mods }] })
const di = (name, o) => add({ kind: 'distro_index', name, serverId: 'srv', ops: ['validate'], files: {}, server: {}, ...o })
const libMod = (n, content, sub) => mod(`g:${n}:1`, 'Library', content, sub ? { subModules: sub } : {})
di('distro validate: good, bad, missing, nested', {
  distro: distroRaw([libMod('good', 'GOOD'), libMod('bad', 'BAD'), libMod('missing', 'MISSING', [libMod('sub-missing', 'SM'), mod('g:sub-good:1', 'Library', 'SG')]), mod('f1', 'File', 'FILE', { artifact: { size: 4, MD5: md5('FILE'), url: '{base}/f1', path: 'cfg/f1.txt' } })]),
  files: { 'common/libraries/g/good/1/good-1.jar': 'GOOD', 'common/libraries/g/bad/1/bad-1.jar': 'xxx', 'common/libraries/g/sub-good/1/sub-good-1.jar': 'SG', 'instances/srv/cfg/f1.txt': 'FILE' },
})
di('distro validate: unknown server id', { serverId: 'nope', distro: distroRaw([]) })
const fg3 = (extra) => distroRaw([mod('net.minecraftforge:forge:1.20.1-47.2.0', 'ForgeHosted', 'F', { subModules: [{ id: '1.20.1-forge-47.2.0', name: 'vm', type: 'VersionManifest', artifact: { size: 1, MD5: md5('{}'), url: '{base}/vm' } }] }), ...(extra || [])])
di('distro loadModLoaderVersionJson: forge gradle 3 (version manifest module)', { ops: ['loadModLoaderVersionJson'], distro: fg3(), files: { 'common/versions/1.20.1-forge-47.2.0/1.20.1-forge-47.2.0.json': '{"id":"1.20.1-forge-47.2.0","a":[1,2]}' } })
di('distro loadModLoaderVersionJson: version manifest file missing', { ops: ['loadModLoaderVersionJson'], distro: fg3() })
di('distro loadModLoaderVersionJson: no version manifest submodule', { ops: ['loadModLoaderVersionJson'], distro: distroRaw([mod('net.minecraftforge:forge:1.20.1-47.2.0', 'ForgeHosted', 'F')]) })
di('distro loadModLoaderVersionJson: fabric', { ops: ['loadModLoaderVersionJson'], distro: distroRaw([mod('net.fabricmc:fabric-loader:0.15.0', 'Fabric', 'F', { subModules: [{ id: 'fabric-loader-0.15.0-1.20.1', name: 'vm', type: 'VersionManifest', artifact: { size: 1, MD5: md5('{}'), url: '{base}/vm' } }] })]), files: { 'common/versions/fabric-loader-0.15.0-1.20.1/fabric-loader-0.15.0-1.20.1.json': '{"id":"fabric-loader-0.15.0-1.20.1"}' } })
di('distro loadModLoaderVersionJson: no mod loader', { ops: ['loadModLoaderVersionJson', 'postDownload'], distro: distroRaw([libMod('x', 'X')]) })
for (const [label, ver] of [['equal to FG2 max', '1.12.2-14.23.5.2847'], ['FG2 lower', '1.12.2-14.23.4.2860'], ['FG3 higher patch', '1.12.2-14.23.5.2848'], ['FG3 higher minor', '1.12.2-14.24.0.1'], ['short version', '1.12.2-14.23']]) {
  di(`distro loadModLoaderVersionJson: ${label} (${ver})`, { ops: ['loadModLoaderVersionJson'], distro: distroRaw([mod(`net.minecraftforge:forge:${ver}`, 'Forge', 'F')], '1.12.2'), files: { [`common/libraries/net/minecraftforge/forge/${ver}/forge-${ver}.jar`]: { b64: forgeZipB64 } } })
}
di('distro loadModLoaderVersionJson: FG2 forge jar missing', { ops: ['loadModLoaderVersionJson'], distro: distroRaw([mod('net.minecraftforge:forge:1.12.2-14.23.5.2860', 'Forge', 'F')], '1.12.2') })
di('distro loadModLoaderVersionJson: complex forge version', { ops: ['loadModLoaderVersionJson'], distro: distroRaw([mod('net.minecraftforge:forge:1.12.2', 'Forge', 'F')], '1.12.2') })

// ---- download engine ------------------------------------------------------------------------
const dl = (name, o) => add({ kind: 'download_file', name, url: '{base}/f', path: '{dir}/out/sub/f.bin', files: {}, server: { '/f': ok('payload-123') }, ...o })
dl('download ok')
dl('download empty body', { server: { '/f': ok('') } })
dl('download 404', { server: {} })
dl('download 500 is not retried', { server: { '/f': [{ status: 500, body: 'boom' }] } })
dl('download truncated once then ok (retry resets progress)', { server: { '/f': [{ status: 200, body: 'part', truncate: true }, { status: 200, body: 'payload-123' }] } })
dl('download truncated forever (10 retries then ReadError)', { server: { '/f': [{ status: 200, body: 'part', truncate: true }] } })
dl('download connection refused (10 retries)', { url: 'http://127.0.0.1:1/f', server: {} })
dl('download follows redirect', { server: { '/f': [{ status: 302, body: '', headers: { Location: '{base}/g' } }], '/g': ok('redirected') } })
dl('download overwrites existing file', { files: { 'out/sub/f.bin': 'OLD-OLD-OLD-OLD-OLD-OLD' } })
add({
  kind: 'download_queue', name: 'queue ok', files: {}, server: { '/a': ok('aaa'), '/b': ok('bbbbbb'), '/c': ok('c') },
  assets: [['a', '{dir}/q/a', '{base}/a', 3], ['b', '{dir}/q/b/b', '{base}/b', 6], ['c', '{dir}/q/c', '{base}/c', 1]],
})
add({
  kind: 'download_queue', name: 'queue with a 404', files: {}, server: { '/a': ok('aaa') },
  assets: [['a', '{dir}/q/a', '{base}/a', 3], ['b', '{dir}/q/b', '{base}/nope', 6]],
})
add({
  kind: 'download_queue', name: 'queue many (more than 15 concurrent slots)', files: {},
  server: Object.fromEntries(Array.from({ length: 40 }, (_, i) => [`/m${i}`, ok(`body-${i}`)])),
  assets: Array.from({ length: 40 }, (_, i) => [`m${i}`, `{dir}/q/m${i}`, `{base}/m${i}`, `body-${i}`.length]),
})

// ---- full repair receiver ---------------------------------------------------------------------
const vmBody = '{"id":"1.20.1-forge-47.2.0","mainClass":"x"}'
const repairDistro = () => ({
  version: '1.0.0', rss: 'x', servers: [{
    id: 'srv-1.20.1', name: 'S', description: 'd', icon: 'i', version: '1.0.0', address: 'localhost:25565', minecraftVersion: '1.20.1', mainServer: true, autoconnect: false,
    modules: [
      mod('net.minecraftforge:forge:1.20.1-47.2.0', 'ForgeHosted', 'FORGE', { subModules: [{ id: '1.20.1-forge-47.2.0', name: 'vm', type: 'VersionManifest', artifact: { size: vmBody.length, MD5: md5(vmBody), url: '{base}/mods/vm' } }] }),
      mod('g:lib:1', 'Library', 'LIB'),
      mod('f1', 'File', 'FILE', { artifact: { size: 4, MD5: md5('FILE'), url: '{base}/mods/f1', path: 'config/f1.txt' } }),
    ],
  }],
})
const repairServer = (over = {}) => ({
  ...mojangServer(),
  '/mods/net.minecraftforge%3Aforge%3A1.20.1-47.2.0': ok('FORGE'), '/mods/vm': ok(vmBody), '/mods/g%3Alib%3A1': ok('LIB'), '/mods/f1': ok('FILE'),
  ...over,
})
const rp = (name, o) => add({ kind: 'repair', name, serverId: 'srv-1.20.1', steps: ['validate', 'download'], distro: repairDistro(), files: {}, server: repairServer(), ...o })
rp('repair fresh install')
rp('repair everything already valid', {
  files: { ...goodLocal, ...Object.fromEntries(Object.keys(assetContents).map((k) => [objPath(k), assetContents[k]])), 'common/libraries/a/lib1/1/lib1-1.jar': jar('lib1'), 'common/libraries/d/nat/1/nat-1-natives-linux.jar': jar('nat'), 'common/libraries/e/nat64/1/nat64-1-natives-linux-64.jar': jar('nat64'), 'common/versions/1.20.1/1.20.1.jar': jar('client'), 'common/assets/log_configs/client-1.12.xml': logXml, 'common/libraries/net/minecraftforge/forge/1.20.1-47.2.0/forge-1.20.1-47.2.0.jar': 'FORGE', 'common/libraries/g/lib/1/lib-1.jar': 'LIB', 'instances/srv-1.20.1/config/f1.txt': 'FILE', 'common/versions/1.20.1-forge-47.2.0/1.20.1-forge-47.2.0.json': vmBody },
  hide: ['/v/1.20.1.json', '/idx/12.json'],
})
rp('repair validate only', { steps: ['validate'] })
rp('repair download before validate', { steps: ['download'] })
rp('repair asset 404 during download', { server: repairServer({ [`/assets/${sha1('BBBBBB').slice(0, 2)}/${sha1('BBBBBB')}`]: undefined }) })
rp('repair asset server connection refused', { server: repairServer({ [`/assets/${sha1('BBBBBB').slice(0, 2)}/${sha1('BBBBBB')}`]: undefined }), assetEndpoint: 'http://127.0.0.1:1/assets' })
rp('repair no distribution file', { distro: null })
rp('repair unknown server id', { serverId: 'nope' })
rp('repair offline mojang manifest, local version json', { files: goodLocal, hide: ['/manifest.json', '/v/1.20.1.json', '/idx/12.json'] })
rp('repair asset declared size differs from received', { server: repairServer({ '/client.jar': ok('different-size-client-content') }) })
rp('repair modules without mod loader', { distro: { ...repairDistro(), servers: [{ ...repairDistro().servers[0], modules: [mod('g:lib:1', 'Library', 'LIB')] }] }, server: repairServer() })

// ---- runner -----------------------------------------------------------------------------------
// Bind the server first (ephemeral port), substitute its URL into the scenario, then install the script.
function startLazy() {
  const state = { script: {}, counts: {} }
  const srv = http.createServer((req, res) => {
    const p = req.url.split('?')[0]
    state.counts[p] = (state.counts[p] || 0) + 1
    const list = state.script[p]
    if (!list) { res.writeHead(404, { 'Content-Length': 0 }); return res.end() }
    const r = list[Math.min(state.counts[p] - 1, list.length - 1)]
    const body = typeof r.body === 'string' ? Buffer.from(r.body) : r.body && r.body.b64 ? Buffer.from(r.body.b64, 'base64') : Buffer.alloc(0)
    res.writeHead(r.status, { 'Content-Length': body.length + (r.truncate ? 100 : 0), 'Content-Type': 'application/octet-stream', ...(r.headers || {}) })
    if (r.truncate) { res.write(body); setTimeout(() => res.destroy(), 20) } else res.end(body)
  })
  return new Promise((resolve) => srv.listen(0, '127.0.0.1', () => resolve({ srv, state, base: `http://127.0.0.1:${srv.address().port}` })))
}

async function exec(scn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'dlgold-'))
  const { srv, state, base } = await startLazy()
  const s = prepare(scn, base, dir)
  state.script = s.server || {}
  materialize(dir, s)
  for (const p of s.hide || []) delete state.script[p] // served before: only needed to build local files
  MojangIndexProcessor.VERSION_MANIFEST_ENDPOINT = base + '/manifest.json'
  MojangIndexProcessor.ASSET_RESOURCE_ENDPOINT = s.assetEndpoint || base + '/assets'
  const common = path.join(dir, 'common'), launcher = path.join(dir, 'launcher'), instances = path.join(dir, 'instances')
  fs.mkdirSync(launcher, { recursive: true })
  sleeps = 0
  let result
  try {
    result = await runKind(s, { dir, common, launcher, instances, base })
  } catch (e) { srv.close(); throw e }
  await new Promise((r) => setTimeout(r, 300)) // let downloads that outlive a failed queue finish
  srv.close()
  result.requests = result.skipFiles ? null : state.counts
  result.files = result.skipFiles ? null : listFiles(dir)
  return { in: scn, base, dir, out: norm(result, base, dir) }
}

async function runKind(s, c) {
  const r = {}
  if (s.kind === 'fileutil') {
    r.results = []
    for (const [p, algo, hash] of s.cases) r.results.push(await validateLocalFile(path.join(c.dir, p), algo, hash))
  } else if (s.kind === 'mojang') {
    const p = new MojangIndexProcessor(c.common, s.version)
    r.ops = []
    for (const op of s.ops) {
      try {
        if (op === 'init') { await p.init(); r.ops.push({ op, ok: true, versionJson: p.versionJson, assetIndex: p.assetIndex }) }
        else if (op === 'getVersionJson') r.ops.push({ op, ok: true, value: await p.getVersionJson() })
        else if (op === 'validate') { let stages = 0; const v = await p.validate(async () => { stages++ }); r.ops.push({ op, ok: true, stages, value: v }) }
      } catch (e) { r.ops.push({ op, ok: false, error: errOf(e) }); break }
    }
  } else if (s.kind === 'distro_index') {
    const distro = new HeliosDistribution(s.distro, c.common, c.instances)
    const p = new DistributionIndexProcessor(c.common, distro, s.serverId)
    r.ops = []
    for (const op of s.ops) {
      try {
        if (op === 'validate') { let stages = 0; const v = await p.validate(async () => { stages++ }); r.ops.push({ op, ok: true, stages, value: v }) }
        else if (op === 'loadModLoaderVersionJson') r.ops.push({ op, ok: true, value: await p.loadModLoaderVersionJson() })
        else if (op === 'postDownload') { await p.postDownload(); r.ops.push({ op, ok: true }) }
      } catch (e) { r.ops.push({ op, ok: false, error: errOf(e) }) }
    }
  } else if (s.kind === 'download_file') {
    const events = []
    try { await downloadFile(s.url, s.path, (p) => events.push(p)); r.ok = true } catch (e) { r.ok = false; r.error = errOf(e) }
    const resets = events.filter((e) => e.transferred === 0 && e.total === 0 && e.percent === 0).length
    // chunking is not deterministic: record only what is not
    r.resets = resets
    r.lastTransferred = events.length ? events[events.length - 1].transferred : null
    r.sleeps = sleeps
  } else if (s.kind === 'download_queue') {
    const assets = s.assets.map(([id, p, url, size]) => ({ id, path: p, url, size, hash: '', algo: 'sha1' }))
    const seen = []
    try { r.received = await downloadQueue(assets, (n) => seen.push(n)); r.ok = true } catch (e) { r.ok = false; r.error = errOf(e) }
    r.lastProgress = seen.length ? seen[seen.length - 1] : null
    r.monotonic = seen.every((v, i) => i === 0 || v >= seen[i - 1])
    if (!r.ok) r.skipFiles = true
  } else if (s.kind === 'repair') {
    if (s.distro) fs.writeFileSync(path.join(c.launcher, 'distribution.json'), JSON.stringify(s.distro))
    const receiver = new FullRepairReceiver()
    r.messages = []
    process.send = (m) => { r.messages.push(m) }
    try {
      for (const step of s.steps) {
        try {
          await receiver.execute(step === 'validate'
            ? { action: 'validate', commonDirectory: c.common, instanceDirectory: c.instances, launcherDirectory: c.launcher, serverId: s.serverId, devMode: false }
            : { action: 'download' })
        } catch (e) {
          let displayable
          try { displayable = await receiver.parseError(e) } catch (_) { /* as ReceiverExecutor */ }
          r.messages.push({ response: 'error', displayable: displayable ?? null, errorName: e.constructor.name, errorMessage: e.message })
          break // the executor process exits on the first error
        }
      }
    } finally { process.send = () => {} } // downloads that outlive a failed queue still report progress
    // The other downloads keep running after the first failure: their files are not deterministic.
    if (r.messages.some((m) => m.response === 'error')) r.skipFiles = true
  }
  return r
}

;(async () => {
  const out = []
  for (const scn of scenarios) {
    process.stderr.write(`recording: ${scn.name}\n`)
    const r = await exec(scn)
    out.push({ name: scn.name, in: scn, out: r.out })
  }
  const dest = path.join(__dirname, '../fixtures/dl_golden.json')
  fs.writeFileSync(dest, JSON.stringify({ node: process.version, scenarios: out }, null, 1))
  process.stderr.write(`wrote ${dest} (${out.length} scenarios)\n`)
  process.exit(0)
})().catch((e) => { console.error(e); process.exit(1) })
