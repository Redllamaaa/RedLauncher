// Builds app/assets/distribution_26.3.json with every URL pointing at the original source
// (Fabric meta/Maven, Modrinth CDN). Sizes and MD5s are computed from the real files.
// Usage: node scripts/gen-distribution.js [mcVersion] [fabricLoaderVersion]
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

const MC = process.argv[2] || "26.3";
const UA = { "User-Agent": "redlauncher-distribution-generator" };
const get = async (url) => {
  const r = await fetch(url, { headers: UA });
  if (!r.ok) throw new Error(`${r.status} ${url}`);
  return Buffer.from(await r.arrayBuffer());
};
const json = async (url) => JSON.parse(await get(url));
const md5 = (b) => crypto.createHash("md5").update(b).digest("hex");
const art = (url, b) => ({ size: b.length, url, MD5: md5(b) });

(async () => {
  const loaders = await json(`https://meta.fabricmc.net/v2/versions/loader/${MC}`);
  const LOADER = process.argv[3] || loaders.find((l) => l.loader.stable).loader.version;
  const purl = `https://meta.fabricmc.net/v2/versions/loader/${MC}/${LOADER}/profile/json`;
  const praw = await get(purl);
  const prof = JSON.parse(praw);

  let loader;
  const subs = [{ id: prof.id, name: "Fabric (version.json)", type: "VersionManifest", artifact: art(purl, praw) }];
  for (const l of prof.libraries) {
    const [g, a, v] = l.name.split(":");
    const url = `${l.url}${g.replace(/\./g, "/")}/${a}/${v}/${a}-${v}.jar`;
    const b = await get(url);
    if (a === "fabric-loader") { loader = { id: l.name, name: "Fabric (fabric-loader)", type: "Fabric", artifact: art(url, b) }; continue; }
    if (l.md5 && md5(b) !== l.md5) throw new Error(`MD5 mismatch ${l.name}`);
    subs.push({ id: l.name, name: `Fabric (${a})`, type: "Library", artifact: art(url, b) });
  }
  loader.subModules = subs;

  // Mods from Modrinth, plus their required dependencies.
  const mods = new Map(); // project id -> module
  const want = fs.readFileSync(path.join(__dirname, "mods.txt"), "utf8").split("\n").map((s) => s.trim()).filter((s) => s && !s.startsWith("#"));
  const add = async (slug, optional) => {
    const proj = await json(`https://api.modrinth.com/v2/project/${slug}`);
    if (mods.has(proj.id)) return;
    const q = `game_versions=${encodeURIComponent(JSON.stringify([MC]))}&loaders=${encodeURIComponent('["fabric"]')}`;
    const [ver] = await json(`https://api.modrinth.com/v2/project/${proj.id}/version?${q}`);
    if (!ver) throw new Error(`${proj.slug} has no Fabric ${MC} release`);
    const f = ver.files.find((x) => x.primary) || ver.files[0];
    const b = await get(f.url);
    if (crypto.createHash("sha512").update(b).digest("hex") !== f.hashes.sha512) throw new Error(`hash mismatch ${f.filename}`);
    mods.set(proj.id, { id: `modrinth.${proj.slug}:${proj.slug}:${ver.version_number}@jar`, name: proj.title, type: "FabricMod", artifact: art(f.url, b), ...(optional ? { required: { value: false } } : {}) });
    for (const d of ver.dependencies) if (d.dependency_type === "required" && d.project_id) await add(d.project_id, false);
  };
  for (const w of want) await add(w.replace(/^\?/, ""), w.startsWith("?"));

  const old = JSON.parse(fs.readFileSync(path.join(__dirname, "../app/assets/distribution.json"), "utf8")).servers[0];
  const server = {
    id: "tsmp-26-3", name: "TSMP 26.3", description: `TSMP, ${MC} (Fabric v${LOADER})`, icon: old.icon, version: "1.0.0",
    address: old.address, minecraftVersion: MC, mainServer: true, autoconnect: true, untrackedFiles: old.untrackedFiles,
    modules: [loader, ...mods.values()],
  };
  fs.writeFileSync(path.join(__dirname, "../app/assets/distribution_26.3.json"), JSON.stringify({ version: "2.2.0", servers: [server] }, null, 2) + "\n");
  console.log(`wrote ${MC} fabric-loader ${LOADER}: ${subs.length} loader libs, ${mods.size} mods`);
})().catch((e) => { console.error(e.message); process.exit(1); });
