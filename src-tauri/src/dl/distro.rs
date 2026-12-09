//! `DistributionIndexProcessor`: lists the distribution modules that are missing or corrupt, and
//! loads the mod loader's version json. Works on the built model of `distribution::build`.
use super::fileutil::{par_map, validate_local_file, version_json_path};
use super::{Asset, DlError, HashAlgo, R};
use crate::mojangutils::mc_version_at_least;
use serde_json::Value;
use std::io::Read;

pub struct DistroProcessor {
    pub common_dir: String,
    pub model: Value,
    pub server_id: String,
}

fn text(v: &Value) -> String {
    v.as_str().map_or_else(|| "undefined".into(), String::from)
}

impl DistroProcessor {
    pub fn new(common_dir: &str, model: Value, server_id: &str) -> Self {
        Self { common_dir: common_dir.into(), model, server_id: server_id.into() }
    }

    pub fn total_stages(&self) -> u64 {
        1
    }

    fn server(&self) -> R<&Value> {
        self.model["servers"]
            .as_array()
            .and_then(|s| s.iter().find(|s| s["rawServer"]["id"].as_str() == Some(&self.server_id)))
            .ok_or_else(|| DlError::guard(format!("Invalid server id {}", self.server_id)))
    }

    pub fn validate(&self, on_stage: &mut dyn FnMut()) -> R<Vec<Asset>> {
        let mut bad = vec![];
        validate_modules(&self.server()?["modules"], &mut bad);
        on_stage();
        Ok(bad)
    }

    pub fn post_download(&self) -> R<()> {
        self.load_mod_loader_version_json().map(|_| ())
    }

    pub fn load_mod_loader_version_json(&self) -> R<Value> {
        let server = self.server()?;
        let module = server["modules"]
            .as_array()
            .and_then(|m| m.iter().find(|m| matches!(m["rawModule"]["type"].as_str(), Some("ForgeHosted" | "Forge" | "Fabric"))))
            .ok_or_else(|| DlError::guard("No mod loader found!"))?;
        let mc = text(&server["rawServer"]["minecraftVersion"]);
        if module["rawModule"]["type"] == "Fabric" || is_forge_gradle3(&mc, module["mavenComponents"]["version"].as_str())? {
            return load_version_manifest(module);
        }
        let path = text(&module["localPath"]);
        let err = |e: &dyn std::fmt::Display| DlError::other(e.to_string());
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).map_err(|e| err(&e))?).map_err(|e| err(&e))?;
        let mut body = String::new();
        zip.by_name("version.json").map_err(|e| err(&e))?.read_to_string(&mut body).map_err(|e| err(&e))?;
        let data: Value = serde_json::from_str(&body).map_err(|e| err(&e))?;
        let write = version_json_path(&self.common_dir, &text(&data["id"]));
        std::fs::create_dir_all(std::path::Path::new(&write).parent().unwrap()).map_err(|e| err(&e))?;
        std::fs::write(&write, format!("{data}\n")).map_err(|e| err(&e))?; // fs-extra's writeJson ends with a newline
        Ok(data)
    }
}

fn validate_modules(modules: &Value, bad: &mut Vec<Asset>) {
    let mut flat = vec![];
    flatten_modules(modules, &mut flat);
    let results = par_map(&flat, |m| check_module(m));
    bad.extend(results.into_iter().flatten());
}

fn flatten_modules<'a>(modules: &'a Value, out: &mut Vec<&'a Value>) {
    for m in modules.as_array().into_iter().flatten() {
        out.push(m);
        flatten_modules(&m["subModules"], out);
    }
}

/// The asset to download for `m`, or `None` when its file is already good.
fn check_module(m: &Value) -> Option<Asset> {
    let (a, path) = (&m["rawModule"]["artifact"], text(&m["localPath"]));
    // MD5 from the distribution, or SHA-1 / SHA-256 (what Modrinth / GitHub publish)
    let (algo, hash) = match (a["sha1"].as_str(), a["sha256"].as_str()) {
        (Some(h), _) => (HashAlgo::Sha1, Some(h)),
        (_, Some(h)) => (HashAlgo::Sha256, Some(h)),
        _ => (HashAlgo::Md5, a["MD5"].as_str()),
    };
    if validate_local_file(&path, algo, hash) {
        return None;
    }
    let size = a["size"].as_u64().or_else(|| a["size"].as_f64().map(|f| f as u64)).unwrap_or(0);
    Some(Asset { id: text(&m["rawModule"]["id"]), hash: hash.map(String::from), algo, size, url: text(&a["url"]), path })
}

fn load_version_manifest(module: &Value) -> R<Value> {
    let vm = module["subModules"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["rawModule"]["type"] == "VersionManifest"))
        .ok_or_else(|| DlError::guard("No mod loader version manifest module found!"))?;
    let path = text(&vm["localPath"]);
    let body = std::fs::read_to_string(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { DlError::other(format!("ENOENT: no such file or directory, open '{path}'")) } else { DlError::other(e.to_string()) }
    })?;
    serde_json::from_str(&body).map_err(|e| DlError::other(e.to_string()))
}

/// Forge 1.13+ and Forge newer than 14.23.5.2847 ship a version manifest; older ones put `version.json` in the jar.
pub fn is_forge_gradle3(mc: &str, forge_version: Option<&str>) -> R<bool> {
    if mc_version_at_least("1.13", mc) {
        return Ok(true);
    }
    let complex = || DlError::other("Forge version is complex (changed).. launcher requires a patch.");
    let ver = forge_version.and_then(|v| v.split('-').nth(1)).ok_or_else(complex)?;
    let parts: Vec<f64> = ver.split('.').map(|p| crate::config::js_number(p).unwrap_or(f64::NAN)).collect();
    for (i, max) in [14.0, 23.0, 5.0, 2847.0].into_iter().enumerate() {
        let v = parts.get(i).copied().unwrap_or(f64::NAN);
        if v > max {
            return Ok(true);
        } else if v < max {
            return Ok(false);
        }
    }
    Ok(false)
}
