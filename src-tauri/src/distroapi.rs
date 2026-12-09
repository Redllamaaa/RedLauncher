//! Port of helios-core's `DistributionAPI` (`common/distribution/DistributionAPI.js`):
//! fetch `distribution.json` from the remote URL, cache it next to the launcher config, fall back
//! to the cache (or the dev file in dev mode), and build the distribution model.
//! Checked against the Node original (with its `got` HTTP client) in `tests/distroapi_golden.rs`
//! using a local HTTP server: requests made, results, and the files left on disk.
//!
//! HTTP behavior follows `got` 11's defaults where it is observable: GET with up to 2 retries on
//! 408/413/429/500/502/503/504/521/522/524 and on connection errors, waiting 1 s then 2 s.
//! Deviations: no random jitter on the wait, `Retry-After` is ignored, and the whole request has a
//! 30 s timeout (`got` had none, so a stalled server would hang the launcher forever).
use crate::config::path_join_all;
use crate::distribution;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::Duration;

type R<T> = Result<T, String>;

const DISTRO_FILE: &str = "distribution.json";
const DISTRO_FILE_DEV: &str = "distribution_dev.json";
const RETRY_STATUS: [u16; 10] = [408, 413, 429, 500, 502, 503, 504, 521, 522, 524];
const RETRIES: u32 = 2;

/// What the JS object holds in fields; the renderer sends it with every call.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub launcher_dir: String,
    pub common_dir: String,
    pub instance_dir: String,
    pub remote_url: String,
    pub dev_mode: bool,
    /// `process.platform` / `process.arch` in Node's naming (for the Java option merge).
    pub platform: String,
    pub arch: String,
}

#[derive(Default)]
pub struct DistributionApi {
    raw: Option<Value>,
    /// The built model (`distribution::build` output). `None` while nothing was built, or after a
    /// build failed (the JS keeps `rawDistribution` set then, and returns `undefined`).
    model: Option<Value>,
    /// Waits between retries; shortened in tests that are not about timing.
    pub retry_wait_unit: Option<Duration>,
}

impl DistributionApi {
    /// The built model, as last loaded.
    pub fn model(&self) -> Option<&Value> {
        self.model.as_ref()
    }

    fn build(&mut self, raw: &Value, p: &Params) -> R<()> {
        let mut raw = raw.clone();
        expand_fabric(&mut raw, &p.common_dir)?;
        expand_modrinth(&mut raw, &p.common_dir)?;
        self.model = Some(distribution::build(raw, &p.common_dir, &p.instance_dir, &p.platform, &p.arch)?);
        Ok(())
    }

    /// `getDistribution()`. `Ok(None)` is JS `undefined`.
    pub fn get_distribution(&mut self, p: &Params) -> R<Option<Value>> {
        if self.raw.is_none() {
            let raw = self.load_distribution(p)?;
            self.raw = Some(raw.clone());
            self.model = None;
            self.build(&raw, p)?;
        }
        Ok(self.model.clone())
    }

    pub fn get_distribution_local_load_only(&mut self, p: &Params) -> R<Option<Value>> {
        if self.raw.is_none() {
            let raw = self.pull_local(p).ok_or("FATAL: Unable to load distribution from local disk.")?;
            self.raw = Some(raw.clone());
            self.model = None;
            self.build(&raw, p)?;
        }
        Ok(self.model.clone())
    }

    pub fn refresh_distribution_or_fallback(&mut self, p: &Params) -> R<Option<Value>> {
        match self.load_distribution_nullable(p)? {
            None => {
                eprintln!("Failed to refresh distribution, falling back to current load (if exists).");
                Ok(self.model.clone())
            }
            Some(raw) => {
                self.raw = Some(raw.clone());
                self.build(&raw, p)?;
                Ok(self.model.clone())
            }
        }
    }

    fn load_distribution(&self, p: &Params) -> R<Value> {
        self.load_distribution_nullable(p)?
            .ok_or_else(|| "FATAL: Unable to load distribution from remote server or local disk.".to_string())
    }

    fn load_distribution_nullable(&self, p: &Params) -> R<Option<Value>> {
        if !p.dev_mode {
            match self.pull_remote(p) {
                Some(distro) => {
                    write_json(&path_join_all(&[&p.launcher_dir, DISTRO_FILE]), &distro)?;
                    Ok(Some(distro))
                }
                None => Ok(self.pull_local(p)),
            }
        } else {
            Ok(self.pull_local(p))
        }
    }

    /// `None` for any failure or a JSON `null` body, as `data == null` in the original.
    fn pull_remote(&self, p: &Params) -> Option<Value> {
        let unit = self.retry_wait_unit.unwrap_or(Duration::from_secs(1));
        let mut attempt = 0u32;
        loop {
            match fetch_json(&p.remote_url) {
                Ok(v) => return Some(v).filter(|v| !v.is_null()),
                Err(e) => {
                    if e.retryable && attempt < RETRIES {
                        attempt += 1;
                        std::thread::sleep(unit * 2u32.pow(attempt - 1));
                        continue;
                    }
                    eprintln!("Error during Pull Remote request: {}", e.message);
                    return None;
                }
            }
        }
    }

    fn pull_local(&self, p: &Params) -> Option<Value> {
        let file = if p.dev_mode { DISTRO_FILE_DEV } else { DISTRO_FILE };
        read_distribution_from_file(&path_join_all(&[&p.launcher_dir, file]))
    }
}

/// `fs-extra`'s `writeJson`: compact JSON plus a final newline; does not create directories.
fn write_json(path: &str, v: &Value) -> R<()> {
    let mut text = serde_json::to_string(v).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(path, text).map_err(|e| e.to_string())
}

fn read_distribution_from_file(path: &str) -> Option<Value> {
    if Path::new(path).exists() {
        let raw = fs::read(path).ok()?;
        match serde_json::from_slice(&raw) {
            Ok(v) => Some(v),
            Err(_) => {
                eprintln!("Malformed distribution file at {path}");
                None
            }
        }
    } else {
        eprintln!("No distribution file found at {path}!");
        None
    }
}

struct FetchError {
    message: String,
    retryable: bool,
}

/// A bare `{"id": "net.fabricmc:fabric-loader:<ver>", "type": "Fabric"}` module (no artifact) is
/// expanded into the loader jar, its libraries and the version manifest, from Fabric's meta profile.
/// The profile of a pinned loader+MC pair never changes, so the copy on disk (left by the download)
/// is reused, which also keeps offline launches working.
// ponytail: no hashes/sizes for expanded files (existence check only, progress bar ignores them).
fn expand_fabric(raw: &mut Value, common_dir: &str) -> R<()> {
    for server in raw["servers"].as_array_mut().into_iter().flatten() {
        let mc = server["minecraftVersion"].as_str().unwrap_or("").to_string();
        for m in server["modules"].as_array_mut().into_iter().flatten() {
            if m["type"] != "Fabric" || m.get("artifact").is_some() {
                continue;
            }
            let ver = m["id"].as_str().and_then(|i| i.rsplit(':').next()).unwrap_or("").to_string();
            let vid = format!("fabric-loader-{ver}-{mc}");
            let url = format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{ver}/profile/json");
            let cached = path_join_all(&[common_dir, "versions", &vid, &format!("{vid}.json")]);
            let profile = match fs::read(&cached).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                Some(v) => v,
                None => fetch_json(&url).map_err(|e| format!("Fabric profile {vid}: {}", e.message))?,
            };
            let mut subs = vec![json!({"id": vid, "name": "Fabric (version.json)", "type": "VersionManifest", "artifact": {"url": url}})];
            for lib in profile["libraries"].as_array().into_iter().flatten() {
                let id = lib["name"].as_str().unwrap_or("");
                let p: Vec<&str> = id.split(':').collect();
                if p.len() != 3 {
                    continue;
                }
                let url = format!("{}{}/{}/{}/{}-{}.jar", lib["url"].as_str().unwrap_or("https://maven.fabricmc.net/"), p[0].replace('.', "/"), p[1], p[2], p[1], p[2]);
                let ty = if p[1] == "fabric-loader" { "Fabric" } else { "Library" };
                subs.push(json!({"id": id, "name": format!("Fabric ({})", p[1]), "type": ty, "artifact": {"url": url}}));
            }
            // the loader library becomes the module itself; the rest are its sub modules
            let i = subs.iter().position(|s| s["type"] == "Fabric").ok_or("Fabric profile has no loader library")?;
            let mut loader = subs.remove(i);
            loader["subModules"] = Value::Array(subs);
            *m = loader;
        }
    }
    Ok(())
}

/// A `FabricMod` with no artifact and a `github.<owner>:<repo>:<tag>@jar` id gets its jar from that release.
/// A `modrinth.<slug>:<name>:<version>@jar` id gets its url and
/// size from Modrinth (the Fabric build with that exact `version_number`). Resolutions are kept in
/// `<common>/modrinth-cache.json` (a published version never changes), so only new mods hit the API.
// Modrinth has no MD5: the sha1 is kept and validate_modules checks it.
fn expand_modrinth(raw: &mut Value, common_dir: &str) -> R<()> {
    let cache_path = path_join_all(&[common_dir, "modrinth-cache.json"]);
    let mut cache: Value = fs::read(&cache_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    let mut dirty = false;
    for server in raw["servers"].as_array_mut().into_iter().flatten() {
        let mc = server["minecraftVersion"].as_str().unwrap_or("").to_string();
        for m in server["modules"].as_array_mut().into_iter().flatten() {
            let id = m["id"].as_str().unwrap_or("").to_string();
            if m["type"] != "FabricMod" || m.get("artifact").is_some() {
                continue;
            }
            if cache[&id]["sha1"].is_null() && cache[&id]["sha256"].is_null() {
                let parts: Vec<&str> = id.split(':').collect();
                let ver = parts.last().unwrap_or(&"").trim_end_matches("@jar");
                cache[&id] = if let Some(slug) = parts[0].strip_prefix("modrinth.") {
                    let vs = fetch_json(&format!("https://api.modrinth.com/v2/project/{slug}/version?loaders=%5B%22fabric%22%5D")).map_err(|e| format!("Modrinth {slug}: {}", e.message))?;
                    // the same version_number can exist for several MC versions: prefer the server's, else the newest
                    let same: Vec<&Value> = vs.as_array().into_iter().flatten().filter(|v| v["version_number"] == ver).collect();
                    let file = same.iter().find(|v| v["game_versions"].as_array().is_some_and(|g| g.iter().any(|x| *x == mc))).or(same.first())
                        .and_then(|v| v["files"].as_array()?.iter().find(|f| f["primary"] == true).or(v["files"].get(0)))
                        .ok_or(format!("Modrinth: no Fabric version {ver} of {slug}"))?;
                    json!({"url": file["url"], "size": file["size"], "sha1": file["hashes"]["sha1"]})
                } else if let Some(owner) = parts[0].strip_prefix("github.") {
                    // github.<owner>:<repo>:<tag>@jar -> the first non-sources .jar asset of that release
                    let repo = parts.get(1).unwrap_or(&"");
                    let rel = fetch_json(&format!("https://api.github.com/repos/{owner}/{repo}/releases/tags/{ver}")).map_err(|e| format!("GitHub {owner}/{repo}: {}", e.message))?;
                    let a = rel["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(".jar") && !n.contains("-sources") && !n.contains("-dev")))
                        .ok_or(format!("GitHub: no .jar asset on {owner}/{repo} {ver}"))?;
                    json!({"url": a["browser_download_url"], "size": a["size"], "sha256": a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"))})
                } else {
                    continue;
                };
                dirty = true;
            }
            m["artifact"] = cache[&id].clone();
        }
    }
    if dirty {
        write_json(&cache_path, &cache)?;
    }
    Ok(())
}

fn fetch_json(url: &str) -> Result<Value, FetchError> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get(url).call().map_err(|e| FetchError {
        retryable: match &e {
            ureq::Error::StatusCode(code) => RETRY_STATUS.contains(code),
            ureq::Error::Io(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::Timeout(_) => true,
            _ => false,
        },
        message: e.to_string(),
    })?;
    let body = resp.body_mut().read_to_string().map_err(|e| FetchError { message: e.to_string(), retryable: true })?;
    // got 11: an empty body is the empty string (not a parse error), which is then not `null`.
    if body.is_empty() {
        return Ok(Value::String(String::new()));
    }
    // A body that is not JSON is a `ParseError` in got: not retried.
    serde_json::from_str(&body).map_err(|e| FetchError { message: e.to_string(), retryable: false })
}

#[cfg(test)]
mod expand_tests {
    use super::*;

    #[test]
    fn bare_fabric_module_expands_from_cached_profile() {
        let dir = std::env::temp_dir().join("rl_expand_fabric");
        let v = dir.join("versions/fabric-loader-0.1-1.0");
        fs::create_dir_all(&v).unwrap();
        fs::write(v.join("fabric-loader-0.1-1.0.json"), r#"{"libraries":[
            {"name":"org.ow2.asm:asm:9.1","url":"https://maven.fabricmc.net/"},
            {"name":"net.fabricmc:fabric-loader:0.1","url":"https://maven.fabricmc.net/"}]}"#).unwrap();
        let mut raw = json!({"servers":[{"minecraftVersion":"1.0","modules":[{"id":"net.fabricmc:fabric-loader:0.1","type":"Fabric"}]}]});
        expand_fabric(&mut raw, dir.to_str().unwrap()).unwrap();
        let m = &raw["servers"][0]["modules"][0];
        assert_eq!(m["artifact"]["url"], "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.1/fabric-loader-0.1.jar");
        assert_eq!(m["subModules"][0]["type"], "VersionManifest");
        assert_eq!(m["subModules"][1]["id"], "org.ow2.asm:asm:9.1");
    }

    #[test]
    fn modrinth_mod_uses_cache_without_network() {
        let dir = std::env::temp_dir().join("rl_expand_modrinth");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("modrinth-cache.json"), r#"{"modrinth.x:x:1@jar":{"url":"https://cdn/x.jar","size":5,"sha1":"ab"}}"#).unwrap();
        let mut raw = json!({"servers":[{"minecraftVersion":"1.0","modules":[{"id":"modrinth.x:x:1@jar","type":"FabricMod"}]}]});
        expand_modrinth(&mut raw, dir.to_str().unwrap()).unwrap();
        assert_eq!(raw["servers"][0]["modules"][0]["artifact"]["size"], 5);
    }
}
