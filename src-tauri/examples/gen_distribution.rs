//! Builds `app/assets/distribution_26.3.json` with every URL pointing at the original source
//! (Fabric meta/Maven, Modrinth CDN); sizes and MD5s come from the real files.
//! Run from `src-tauri`: `cargo run --example gen_distribution -- [mcVersion]`
//! Mods come from `scripts/mods.txt` (`slug[=versionId]`, `?` prefix = optional; required deps are added).
use md5::{Digest as _, Md5};
use serde_json::{json, Value};
use sha2::Sha512;
use std::{collections::HashSet, fs, sync::OnceLock};

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn get(url: &str) -> R<Vec<u8>> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| ureq::Agent::config_builder().user_agent("redlauncher-distribution-generator").build().into());
    Ok(agent.get(url).call()?.body_mut().with_config().limit(1 << 30).read_to_vec()?)
}
fn md5(b: &[u8]) -> String {
    format!("{:x}", Md5::digest(b))
}
fn art(url: &str, b: &[u8]) -> Value {
    json!({"size": b.len(), "url": url, "MD5": md5(b)})
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn api(path: &str) -> R<Value> {
    Ok(serde_json::from_slice(&get(&format!("https://api.modrinth.com/v2/{path}"))?)?)
}

/// Adds a mod (and its required dependencies, unless `listed` in mods.txt, which pins its own version) to `out`.
/// `Ok(false)` = no Fabric release was found.
fn add_mod(slug: &str, pin: Option<&str>, optional: bool, mc: &str, listed: &HashSet<String>, seen: &mut HashSet<String>, out: &mut Vec<Value>) -> R<bool> {
    let proj = api(&format!("project/{slug}"))?;
    if !seen.insert(s(&proj["id"]).to_string()) {
        return Ok(true);
    }
    let ver = match pin {
        Some(id) => Some(api(&format!("version/{id}"))?),
        None => {
            let q = format!("game_versions=%5B%22{mc}%22%5D&loaders=%5B%22fabric%22%5D");
            api(&format!("project/{}/version?{q}", s(&proj["id"])))?.get(0).cloned()
        }
    };
    let Some(ver) = ver else { return Ok(false) };
    let files = ver["files"].as_array().ok_or("no files")?;
    let f = files.iter().find(|f| f["primary"] == true).unwrap_or(&files[0]);
    let b = get(s(&f["url"]))?;
    if format!("{:x}", Sha512::digest(&b)) != s(&f["hashes"]["sha512"]) {
        return Err(format!("hash mismatch {}", s(&f["filename"])).into());
    }
    let mut m = json!({
        "id": format!("modrinth.{0}:{0}:{1}@jar", s(&proj["slug"]), s(&ver["version_number"])),
        "name": proj["title"], "type": "FabricMod", "artifact": art(s(&f["url"]), &b),
    });
    if optional {
        m["required"] = json!({"value": false});
    }
    out.push(m);
    for d in ver["dependencies"].as_array().into_iter().flatten() {
        let id = s(&d["project_id"]);
        if d["dependency_type"] == "required" && !id.is_empty() && !listed.contains(id) && !add_mod(id, d["version_id"].as_str(), false, mc, listed, seen, out)? {
            eprintln!("warning: dependency {} has no Fabric {mc} release, skipped", s(&d["project_id"]));
        }
    }
    Ok(true)
}

fn main() -> R<()> {
    let mc = std::env::args().nth(1).unwrap_or_else(|| "26.3".into());
    let loaders: Value = serde_json::from_slice(&get(&format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"))?)?;
    let loader_v = s(&loaders.as_array().and_then(|a| a.iter().find(|l| l["loader"]["stable"] == true)).ok_or("no stable loader")?["loader"]["version"]).to_string();
    let purl = format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader_v}/profile/json");
    let praw = get(&purl)?;
    let prof: Value = serde_json::from_slice(&praw)?;

    let mut loader = Value::Null;
    let mut subs = vec![json!({"id": prof["id"], "name": "Fabric (version.json)", "type": "VersionManifest", "artifact": art(&purl, &praw)})];
    for l in prof["libraries"].as_array().ok_or("no libraries")? {
        let name = s(&l["name"]);
        let p: Vec<&str> = name.split(':').collect();
        let url = format!("{}{}/{}/{}/{}-{}.jar", s(&l["url"]), p[0].replace('.', "/"), p[1], p[2], p[1], p[2]);
        let b = get(&url)?;
        if p[1] == "fabric-loader" {
            loader = json!({"id": name, "name": "Fabric (fabric-loader)", "type": "Fabric", "artifact": art(&url, &b)});
            continue;
        }
        if l["md5"].is_string() && md5(&b) != s(&l["md5"]) {
            return Err(format!("MD5 mismatch {name}").into());
        }
        subs.push(json!({"id": name, "name": format!("Fabric ({})", p[1]), "type": "Library", "artifact": art(&url, &b)}));
    }
    println!("fabric-loader {loader_v}: {} loader libs", subs.len());
    loader["subModules"] = Value::Array(subs);

    let list = fs::read_to_string("../scripts/mods.txt")?;
    let entries: Vec<&str> = list.lines().map(str::trim).filter(|w| !w.is_empty() && !w.starts_with('#')).collect();
    let split = |w: &'_ str| { let w2 = w.trim_start_matches('?'); w2.split_once('=').map_or((w2.to_string(), None), |(a, b)| (a.to_string(), Some(b.to_string()))) };
    let mut listed = HashSet::new();
    for w in &entries {
        listed.insert(s(&api(&format!("project/{}", split(w).0))?["id"]).to_string());
    }
    let (mut seen, mut modules) = (HashSet::new(), vec![loader]);
    for w in &entries {
        let (slug, pin) = split(w);
        if !add_mod(&slug, pin.as_deref(), w.starts_with('?'), &mc, &listed, &mut seen, &mut modules)? {
            return Err(format!("{slug} has no Fabric {mc} release").into());
        }
    }

    let server = json!({
        "id": "tsmp-26-3", "name": "TSMP 26.3", "description": format!("TSMP, {mc} (Fabric v{loader_v})"),
        "icon": "https://raw.githubusercontent.com/Redllamaaa/RedLauncher/master/app/assets/images/distribution_icons/tsmp4deathhill.png",
        "version": "1.0.0", "address": "135.125.123.114:25578", "minecraftVersion": mc, "mainServer": true, "autoconnect": true,
        "untrackedFiles": [{"appliesTo": ["files"], "patterns": ["config/*.cfg", "config/**/*.yml", "*.dat", "options.txt"]}],
        "modules": modules,
    });
    fs::write("../app/assets/distribution_26.3.json", serde_json::to_string_pretty(&json!({"version": "2.2.0", "servers": [server]}))? + "\n")?;
    println!("wrote {} mods", modules.len() - 1);
    Ok(())
}
