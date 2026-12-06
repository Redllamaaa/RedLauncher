//! Builds `app/assets/distribution_26.3.json` with every URL pointing at the original source
//! (Fabric meta/Maven, Modrinth CDN); sizes and MD5s come from the real files.
//! Run from `src-tauri`: `cargo run --example gen_distribution -- [mcVersion] [fabricLoaderVersion]`
//! Mods come from `scripts/mods.txt` (Modrinth slugs; `?` prefix = optional; required deps are added).
use md5::{Digest as _, Md5};
use serde_json::{json, Map, Value};
use sha2::Sha512;
use std::{collections::HashSet, fs};

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn get(url: &str) -> R<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().user_agent("redlauncher-distribution-generator").build().into();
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

fn add_mod(slug: &str, pin: Option<&str>, optional: bool, dep: bool, mc: &str, seen: &mut HashSet<String>, out: &mut Vec<Value>) -> R<()> {
    let proj: Value = serde_json::from_slice(&get(&format!("https://api.modrinth.com/v2/project/{slug}"))?)?;
    if !seen.insert(s(&proj["id"]).to_string()) {
        return Ok(());
    }
    let vers: Value = match pin {
        Some(id) => json!([serde_json::from_slice::<Value>(&get(&format!("https://api.modrinth.com/v2/version/{id}"))?)?]),
        None => {
            let q = format!("game_versions=%5B%22{mc}%22%5D&loaders=%5B%22fabric%22%5D");
            serde_json::from_slice(&get(&format!("https://api.modrinth.com/v2/project/{}/version?{q}", s(&proj["id"])))?)?
        }
    };
    let Some(ver) = vers.get(0) else {
        if dep {
            eprintln!("warning: dependency {} has no Fabric {mc} release, skipped", s(&proj["slug"]));
            return Ok(());
        }
        return Err(format!("{} has no Fabric {mc} release", s(&proj["slug"])).into());
    };
    let files = ver["files"].as_array().ok_or("no files")?;
    let f = files.iter().find(|f| f["primary"] == true).unwrap_or(&files[0]);
    let b = get(s(&f["url"]))?;
    if format!("{:x}", Sha512::digest(&b)) != s(&f["hashes"]["sha512"]) {
        return Err(format!("hash mismatch {}", s(&f["filename"])).into());
    }
    let mut m = Map::new();
    m.insert("id".into(), json!(format!("modrinth.{0}:{0}:{1}@jar", s(&proj["slug"]), s(&ver["version_number"]))));
    m.insert("name".into(), proj["title"].clone());
    m.insert("type".into(), json!("FabricMod"));
    m.insert("artifact".into(), art(s(&f["url"]), &b));
    if optional {
        m.insert("required".into(), json!({"value": false}));
    }
    out.push(Value::Object(m));
    for d in ver["dependencies"].as_array().into_iter().flatten() {
        if d["dependency_type"] == "required" && d["project_id"].is_string() {
            add_mod(s(&d["project_id"]), d["version_id"].as_str(), false, true, mc, seen, out)?;
        }
    }
    Ok(())
}

fn main() -> R<()> {
    let args: Vec<String> = std::env::args().collect();
    let mc = args.get(1).map(String::as_str).unwrap_or("26.3");
    let loaders: Value = serde_json::from_slice(&get(&format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"))?)?;
    let loader_v = match args.get(2) {
        Some(v) => v.clone(),
        None => s(&loaders.as_array().and_then(|a| a.iter().find(|l| l["loader"]["stable"] == true)).ok_or("no stable loader")?["loader"]["version"]).to_string(),
    };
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
    let n_libs = subs.len();
    loader["subModules"] = Value::Array(subs);

    let (mut seen, mut mods) = (HashSet::new(), vec![]);
    let list = fs::read_to_string("../scripts/mods.txt")?;
    for w in list.lines().map(str::trim).filter(|w| !w.is_empty() && !w.starts_with('#')) {
        let (slug, pin) = match w.trim_start_matches('?').split_once('=') {
            Some((a, b)) => (a, Some(b)),
            None => (w.trim_start_matches('?'), None),
        };
        add_mod(slug, pin, w.starts_with('?'), false, mc, &mut seen, &mut mods)?;
    }

    let old: Value = serde_json::from_str(&fs::read_to_string("../app/assets/distribution.json")?)?;
    let old = &old["servers"][0];
    let mut modules = vec![loader];
    modules.extend(mods.iter().cloned());
    let server = json!({
        "id": "tsmp-26-3", "name": "TSMP 26.3", "description": format!("TSMP, {mc} (Fabric v{loader_v})"),
        "icon": old["icon"], "version": "1.0.0", "address": old["address"], "minecraftVersion": mc,
        "mainServer": true, "autoconnect": true, "untrackedFiles": old["untrackedFiles"], "modules": modules,
    });
    let text = serde_json::to_string_pretty(&json!({"version": "2.2.0", "servers": [server]}))? + "\n";
    fs::write("../app/assets/distribution_26.3.json", text)?;
    println!("wrote {mc} fabric-loader {loader_v}: {n_libs} loader libs, {} mods", mods.len());
    Ok(())
}
