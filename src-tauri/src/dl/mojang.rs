//! `MojangIndexProcessor`: loads the version manifest, version json and asset index (with the
//! local copy as cache and as offline fallback) and lists what is missing or corrupt.
use super::engine::{agent, request_error};
use super::fileutil::*;
use super::{Asset, DlError, HashAlgo, R};
use crate::config::path_join_all;
use crate::mojangutils::{get_mojang_os, is_library_compatible};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const ASSET_RESOURCES: &str = "https://resources.download.minecraft.net";
/// got 11's retry list for GET.
const RETRY_STATUS: [u16; 10] = [408, 413, 429, 500, 502, 503, 504, 521, 522, 524];
const RETRIES: u32 = 2;

/// The two endpoints are static fields in the original; the tests point them at a local server.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub manifest: String,
    pub asset_resources: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self { manifest: MANIFEST.into(), asset_resources: ASSET_RESOURCES.into() }
    }
}

/// The result of `validate`: what has to be downloaded, in the original's group order.
#[derive(Debug, Default)]
pub struct Validated {
    pub assets: Vec<Asset>,
    pub libraries: Vec<Asset>,
    pub client: Vec<Asset>,
    pub misc: Vec<Asset>,
}

impl Validated {
    pub fn to_json(&self) -> Value {
        let l = |v: &Vec<Asset>| Value::Array(v.iter().map(Asset::to_json).collect());
        serde_json::json!({ "assets": l(&self.assets), "libraries": l(&self.libraries), "client": l(&self.client), "misc": l(&self.misc) })
    }
    pub fn all(self) -> Vec<Asset> {
        [self.assets, self.libraries, self.client, self.misc].concat()
    }
}

pub struct MojangProcessor {
    pub common_dir: String,
    pub version: String,
    pub endpoints: Endpoints,
    /// The wait before the first JSON GET retry (one second in the original; the second waits twice).
    pub retry_unit: Duration,
    pub platform: String,
    pub arch: String,
    pub version_json: Option<Value>,
    pub asset_index: Option<Value>,
}

/// A JSON GET with got's defaults. `None` for any failure or a `null` body: the original turns every
/// error into `null` here (`handleGotError`).
pub fn get_json(url: &str, unit: Duration) -> Option<Value> {
    let mut attempt = 0u32;
    loop {
        let retry = match agent().get(url).call() {
            Err(e) => {
                eprintln!("[MojangIndexProcessor] request to {url} failed: {}", request_error(&e, url).message);
                true
            }
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if (200..300).contains(&status) {
                    return match resp.body_mut().read_to_string() {
                        // An empty body is the empty string (got 11), a body that is not JSON is a ParseError.
                        Ok(b) if b.is_empty() => Some(Value::String(String::new())),
                        Ok(b) => serde_json::from_str::<Value>(&b).ok().filter(|v| !v.is_null()),
                        Err(_) => None,
                    };
                }
                RETRY_STATUS.contains(&status)
            }
        };
        if !retry || attempt >= RETRIES {
            return None;
        }
        attempt += 1;
        std::thread::sleep(unit * 2u32.pow(attempt - 1));
    }
}

impl MojangProcessor {
    pub fn new(common_dir: &str, version: &str, platform: &str, arch: &str) -> Self {
        Self {
            common_dir: common_dir.into(),
            version: version.into(),
            endpoints: Endpoints::default(),
            retry_unit: Duration::from_secs(1),
            platform: platform.into(),
            arch: arch.into(),
            version_json: None,
            asset_index: None,
        }
    }

    fn asset_path(&self) -> String {
        path_join_all(&[&self.common_dir, "assets"])
    }

    pub fn total_stages(&self) -> u64 {
        4
    }

    pub fn init(&mut self) -> R<()> {
        let manifest = self.load_version_manifest();
        let vj = self.load_version_json(&self.version.clone(), manifest.as_ref())?;
        self.version_json = Some(vj.clone());
        self.asset_index = Some(self.load_asset_index(&vj)?);
        Ok(())
    }

    /// Callable without `init`.
    pub fn get_version_json(&self) -> R<Value> {
        let manifest = self.load_version_manifest();
        self.load_version_json(&self.version, manifest.as_ref())
    }

    fn load_asset_index(&self, vj: &Value) -> R<Value> {
        let ai = &vj["assetIndex"];
        let id = js(&ai["id"]);
        let path = path_join_all(&[&self.asset_path(), "indexes", &format!("{id}.json")]);
        self.load_content(&js(&ai["url"]), &path, Some((HashAlgo::Sha1, &js(&ai["sha1"]))))?
            .ok_or_else(|| DlError::guard(format!("Failed to download {id} asset index.")))
    }

    fn load_version_json(&self, version: &str, manifest: Option<&Value>) -> R<Value> {
        let path = version_json_path(&self.common_dir, version);
        if let Some(m) = manifest {
            let info = m["versions"].as_array().and_then(|a| a.iter().find(|v| v["id"].as_str() == Some(version)));
            let info = info.ok_or_else(|| DlError::guard(format!("Invalid version: {version}.")))?;
            self.load_content(&js(&info["url"]), &path, Some((HashAlgo::Sha1, &js(&info["sha1"]))))?
                .ok_or_else(|| DlError::guard(format!("Failed to download {version} json index.")))
        } else if Path::new(&path).exists() {
            let buf = std::fs::read(&path).map_err(|e| DlError::other(e.to_string()))?;
            serde_json::from_slice(&buf).map_err(|e| DlError::other(e.to_string()))
        } else {
            Err(DlError::guard(format!("Unable to load version manifest and {version} json index does not exist locally.")))
        }
    }

    /// The local file if it is there (and matches `hash`), else the url (which is then saved).
    /// `Ok(None)` is the original's `null`: nothing local, and the download failed.
    fn load_content(&self, url: &str, path: &str, hash: Option<(HashAlgo, &str)>) -> R<Option<Value>> {
        let local = || -> std::io::Result<Option<Value>> {
            if !Path::new(path).exists() {
                return Ok(None);
            }
            let buf = std::fs::read(path)?;
            if let Some((algo, want)) = hash {
                if calculate_hash_by_buffer(&buf, algo) != want {
                    return Ok(None);
                }
            }
            Ok(Some(serde_json::from_slice(&buf)?))
        };
        match local() {
            Ok(Some(v)) => return Ok(Some(v)),
            Ok(None) => {}
            Err(_) => return Err(DlError::guard(format!("Failure while loading {path}."))),
        }
        let Some(body) = get_json(url, self.retry_unit) else { return Ok(None) };
        if let Some(dir) = Path::new(path).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, body.to_string());
        Ok(Some(body))
    }

    fn load_version_manifest(&self) -> Option<Value> {
        get_json(&self.endpoints.manifest, self.retry_unit)
    }

    pub fn validate(&self, on_stage: &mut dyn FnMut()) -> R<Validated> {
        let undefined = || DlError::type_error("Cannot read properties of undefined (reading 'objects')");
        let (vj, ai) = (self.version_json.as_ref().ok_or_else(undefined)?, self.asset_index.as_ref().ok_or_else(undefined)?);
        let assets = self.validate_assets(ai)?;
        on_stage();
        let libraries = self.validate_libraries(vj)?;
        on_stage();
        let client = self.validate_client(vj);
        on_stage();
        let misc = self.validate_log_config(vj);
        on_stage();
        Ok(Validated { assets, libraries, client, misc })
    }

    pub fn post_download(&self) {}

    fn validate_assets(&self, ai: &Value) -> R<Vec<Asset>> {
        let dir = path_join_all(&[&self.asset_path(), "objects"]);
        let objects: Vec<_> = ai["objects"].as_object().ok_or_else(|| DlError::other("TypeError"))?.iter().collect();
        let checked = par_map(&objects, |(id, entry)| {
            let hash = js(&entry["hash"]);
            let pre: String = hash.chars().take(2).collect();
            let path = path_join_all(&[&dir, &pre, &hash]);
            let size = size(&entry["size"]);
            (!validate_asset_object(&path, &hash, size)).then(|| {
                let url = format!("{}/{pre}/{hash}", self.endpoints.asset_resources);
                Asset { id: (*id).clone(), hash: Some(hash), algo: HashAlgo::Sha1, size, url, path }
            })
        });
        // several names can share one object: download it once, not concurrently into the same .part
        let mut seen = std::collections::HashSet::new();
        Ok(checked.into_iter().flatten().filter(|a| seen.insert(a.path.clone())).collect())
    }

    fn validate_libraries(&self, vj: &Value) -> R<Vec<Asset>> {
        let lib_dir = library_dir(&self.common_dir);
        let mut candidates = vec![];
        for lib in vj["libraries"].as_array().ok_or_else(|| DlError::other("TypeError"))? {
            if !is_library_compatible(&lib["rules"], &lib["natives"], &self.platform).map_err(DlError::other)? {
                continue;
            }
            let artifact = if lib["natives"].is_null() {
                &lib["downloads"]["artifact"]
            } else {
                let os = get_mojang_os(&self.platform);
                let classifier = js(&lib["natives"][os]).replace("${arch}", &self.arch.replace('x', ""));
                &lib["downloads"]["classifiers"][classifier.as_str()]
            };
            if artifact.is_null() {
                return Err(DlError::type_error("Cannot read properties of undefined (reading 'path')"));
            }
            let path = path_join_all(&[&lib_dir, &js(&artifact["path"])]);
            let hash = js(&artifact["sha1"]);
            candidates.push(Asset { id: js(&lib["name"]), hash: Some(hash), algo: HashAlgo::Sha1, size: size(&artifact["size"]), url: js(&artifact["url"]), path });
        }
        let ok = par_map(&candidates, |a| validate_local_file(&a.path, HashAlgo::Sha1, a.hash.as_deref()));
        Ok(candidates.into_iter().zip(ok).filter(|(_, ok)| !ok).map(|(a, _)| a).collect())
    }

    fn validate_client(&self, vj: &Value) -> Vec<Asset> {
        let version = js(&vj["id"]);
        let path = version_jar_path(&self.common_dir, &version);
        let c = &vj["downloads"]["client"];
        let hash = js(&c["sha1"]);
        if validate_local_file(&path, HashAlgo::Sha1, Some(&hash)) {
            return vec![];
        }
        vec![Asset { id: format!("{version} client"), hash: Some(hash), algo: HashAlgo::Sha1, size: size(&c["size"]), url: js(&c["url"]), path }]
    }

    fn validate_log_config(&self, vj: &Value) -> Vec<Asset> {
        let f = &vj["logging"]["client"]["file"];
        let path = path_join_all(&[&self.asset_path(), "log_configs", &js(&f["id"])]);
        let hash = js(&f["sha1"]);
        if validate_local_file(&path, HashAlgo::Sha1, Some(&hash)) {
            return vec![];
        }
        vec![Asset { id: js(&f["id"]), hash: Some(hash), algo: HashAlgo::Sha1, size: size(&f["size"]), url: js(&f["url"]), path }]
    }
}

fn js(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "undefined".into(),
        other => other.to_string(),
    }
}

fn size(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)).unwrap_or(0)
}
