//! Finding and validating Java installs.
use crate::config::{is_js_space, js_parse_int, js_to_string, num, path_join, path_join_all};
use crate::semverutil::satisfies;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

type R<T> = Result<T, String>;

fn type_error<T>(what: &str) -> R<T> {
    Err(format!("TypeError: {what}"))
}

/// `Platform`/`Architecture` as Node names them.
pub struct Env {
    pub platform: String,
    pub arch: String,
}

pub fn java_exec_from_root(env: &Env, root: &str) -> String {
    match env.platform.as_str() {
        "win32" => path_join_all(&[root, "bin", "javaw.exe"]),
        "darwin" => path_join_all(&[root, "Contents", "Home", "bin", "java"]),
        "linux" => path_join_all(&[root, "bin", "java"]),
        _ => root.to_string(),
    }
}

fn sep(env: &Env) -> &'static str {
    if env.platform == "win32" { "\\" } else { "/" }
}

pub fn ensure_java_dir_is_root(env: &Env, dir: &str) -> String {
    let needle = if env.platform == "darwin" {
        "/Contents/Home".to_string()
    } else {
        let s = sep(env);
        format!("{s}bin{s}java")
    };
    // JS indexOf/substring work in UTF-16 units, but cutting at a match is the same in UTF-8.
    match dir.find(&needle) {
        Some(i) => dir[..i].to_string(),
        None => dir.to_string(),
    }
}

pub fn is_java_exec_path(env: &Env, p: &str) -> bool {
    let s = sep(env);
    match env.platform.as_str() {
        "win32" => p.ends_with(&format!("bin{s}javaw.exe")),
        "darwin" | "linux" => p.ends_with(&format!("bin{s}java")),
        _ => false,
    }
}

fn dot_re(legacy: bool) -> &'static Regex {
    static L: OnceLock<Regex> = OnceLock::new();
    static S: OnceLock<Regex> = OnceLock::new();
    // JS `.` excludes \n \r    , and `\d` is ASCII only.
    if legacy {
        L.get_or_init(|| Regex::new(r"1[^\n\r\u{2028}\u{2029}]([0-9]+)[^\n\r\u{2028}\u{2029}]([0-9]+)_([0-9]+)(?:-b[0-9]+)?").unwrap())
    } else {
        S.get_or_init(|| Regex::new(r"([0-9]+)\.([0-9]+)[^\n\r\u{2028}\u{2029}]([0-9]+)(?:[+.][0-9]+)?").unwrap())
    }
}

/// `{major, minor, patch}` as JS numbers, or `None` when the string does not parse.
pub fn parse_java_runtime_version(ver: &str) -> Option<[f64; 3]> {
    let re = dot_re(ver.starts_with("1."));
    let c = re.captures(ver)?;
    let n = |i: usize| c[i].parse::<f64>().unwrap_or(f64::NAN);
    Some([n(1), n(2), n(3)])
}

pub fn java_version_to_string(v: [f64; 3]) -> String {
    format!("{}.{}.{}", js_to_string(&num(v[0])), js_to_string(&num(v[1])), js_to_string(&num(v[2])))
}

/// `getHotSpotSettings`: run `java -XshowSettings:properties -version` and parse stderr.
/// `Ok(None)` is the JS `null` (missing path or failed run).
pub fn get_hot_spot_settings(exec_path: &str) -> R<Option<Map<String, Value>>> {
    let exe = if exec_path.contains("javaw.exe") { exec_path.replacen("javaw.exe", "java.exe", 1) } else { exec_path.to_string() };
    if !Path::new(exec_path).exists() {
        return Ok(None);
    }
    let out = match Command::new(&exe).args(["-XshowSettings:properties", "-version"]).output() {
        Ok(o) if o.status.success() => o,
        _ => return Ok(None),
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut ret: Map<String, Value> = Map::new();
    let mut last: Option<String> = None;
    for prop in stderr.split('\n') {
        if prop.starts_with("        ") {
            let key = last.clone().unwrap_or_else(|| "null".into());
            let cur = ret.remove(&key).unwrap_or(Value::Null);
            let mut arr = match cur {
                Value::Array(a) => a,
                other => vec![other],
            };
            arr.push(Value::String(prop.trim_matches(is_js_space).to_string()));
            ret.insert(key, Value::Array(arr));
        } else if prop.starts_with("    ") {
            let mut parts = prop.split('=');
            let key = parts.next().unwrap_or("").trim_matches(is_js_space).to_string();
            let Some(val) = parts.next() else {
                return type_error("Cannot read properties of undefined (reading 'trim')");
            };
            ret.insert(key.clone(), Value::String(val.trim_matches(is_js_space).to_string()));
            last = Some(key);
        }
    }
    if let Some(v) = ret.get("java.library.path") {
        if !v.is_array() {
            let v = v.clone();
            ret.insert("java.library.path".into(), Value::Array(vec![v]));
        }
    }
    Ok(Some(ret))
}

pub fn resolve_jvm_settings(env: &Env, paths: &[String]) -> R<Vec<(String, Map<String, Value>)>> {
    let mut ret: Vec<(String, Map<String, Value>)> = vec![];
    for p in paths {
        if let Some(s) = get_hot_spot_settings(&java_exec_from_root(env, p))? {
            // Object keys: a repeated path overwrites in place.
            match ret.iter_mut().find(|(k, _)| k == p) {
                Some(e) => e.1 = s,
                None => ret.push((p.clone(), s)),
            }
        }
    }
    Ok(ret)
}

#[derive(Clone)]
struct Details {
    semver: [f64; 3],
    semver_str: String,
    vendor: Value,
    path: String,
}

fn filter_applicable(env: &Env, resolved: &[(String, Map<String, Value>)], range: &str) -> R<Vec<Details>> {
    let arm = env.arch == "arm64";
    let mut out = vec![];
    for (path, s) in resolved {
        let get = |k: &str| s.get(k).cloned().unwrap_or(Value::Null);
        if js_parse_int(&get("sun.arch.data.model")) != Some(64.0) {
            continue;
        }
        if arm && s.get("os.arch").and_then(Value::as_str) != Some("aarch64") {
            continue;
        }
        let Some(ver) = s.get("java.version").and_then(Value::as_str) else {
            return type_error("verString.startsWith is not a function");
        };
        let Some(parsed) = parse_java_runtime_version(ver) else { continue };
        let semver_str = java_version_to_string(parsed);
        if satisfies(&semver_str, range) {
            out.push(Details { semver: parsed, semver_str, vendor: get("java.vendor"), path: path.clone() });
        }
    }
    Ok(out)
}

/// The comparator of `rankApplicableJvms`; it is not a total order (two non-JDK paths of the same
/// version compare as -1 both ways), so the sort below copies V8's algorithm.
fn rank_cmp(a: &Details, b: &Details) -> f64 {
    let (x, y) = (a.semver, b.semver);
    if x[0] == y[0] {
        if x[1] == y[1] {
            if x[2] == y[2] {
                if a.path.to_lowercase().contains("jdk") {
                    if b.path.to_lowercase().contains("jdk") { 0.0 } else { 1.0 }
                } else {
                    -1.0
                }
            } else {
                (x[2] - y[2]) * -1.0
            }
        } else {
            (x[1] - y[1]) * -1.0
        }
    } else {
        (x[0] - y[0]) * -1.0
    }
}

/// V8's `Array.prototype.sort` for short arrays (one run: count the run, then binary insertion).
fn v8_sort<T: Clone>(a: &mut Vec<T>, cmp: impl Fn(&T, &T) -> f64) {
    let n = a.len();
    if n < 2 {
        return;
    }
    if n >= 64 {
        a.sort_by(|x, y| cmp(x, y).partial_cmp(&0.0).unwrap_or(Ordering::Equal));
        return;
    }
    // CountAndMakeRun
    let mut run = 2;
    let descending = cmp(&a[1], &a[0]) < 0.0;
    let mut i = 2;
    while i < n {
        let o = cmp(&a[i], &a[i - 1]);
        if descending { if o >= 0.0 { break } } else if o < 0.0 { break }
        run += 1;
        i += 1;
    }
    if descending {
        a[..run].reverse();
    }
    // BinaryInsertionSort from the end of the run
    for start in run..n {
        let pivot = a[start].clone();
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + ((right - left) >> 1);
            if cmp(&pivot, &a[mid]) < 0.0 { right = mid } else { left = mid + 1 }
        }
        a[left..=start].rotate_right(1);
        a[left] = pivot;
    }
}

fn to_json(d: &Details) -> Value {
    let mut m = json!({
        "semver": { "major": num(d.semver[0]), "minor": num(d.semver[1]), "patch": num(d.semver[2]) },
        "semverStr": d.semver_str,
        "path": d.path,
    });
    if !d.vendor.is_null() {
        m["vendor"] = d.vendor.clone();
    }
    m
}

fn best(env: &Env, paths: &[String], range: &str) -> R<Value> {
    let resolved = resolve_jvm_settings(env, paths)?;
    let mut details = filter_applicable(env, &resolved, range)?;
    v8_sort(&mut details, rank_cmp);
    Ok(details.first().map_or(Value::Null, to_json))
}

/// `validateSelectedJvm(path, semverRange)`.
pub fn validate_selected_jvm(env: &Env, path: &str, range: &str) -> R<Value> {
    if !Path::new(path).exists() {
        return Ok(Value::Null);
    }
    best(env, &[path.to_string()], range)
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

fn dir_discover(env: &Env, dirs: &[String]) -> Vec<String> {
    let mut res: Vec<String> = vec![];
    for d in dirs {
        if !exists(d) {
            continue;
        }
        let mut files: Vec<String> = std::fs::read_dir(d)
            .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        files.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        for f in files {
            let full = path_join(d, &f);
            if exists(&java_exec_from_root(env, &full)) && !res.contains(&full) {
                res.push(full);
            }
        }
    }
    res
}

fn env_discover(env: &Env, keys: &[&str]) -> Vec<String> {
    let mut res: Vec<String> = vec![];
    for k in keys {
        if let Ok(v) = std::env::var(k) {
            let root = ensure_java_dir_is_root(env, &v);
            if exists(&root) && !res.contains(&root) {
                res.push(root);
            }
        }
    }
    res
}

/// `getValidatableJavaPaths` (Windows registry and drive scanning are not ported).
pub fn validatable_java_paths(env: &Env, data_dir: &str) -> R<Vec<String>> {
    let runtime = path_join_all(&[data_dir, "runtime", &env.arch]);
    let keys = ["JAVA_HOME", "JRE_HOME", "JDK_HOME"];
    let mut paths = env_discover(env, &keys);
    let mut add = |more: Vec<String>| {
        for p in more {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    };
    match env.platform.as_str() {
        // ponytail: no registry lookup; covers common vendor dirs under Program Files, add reg scan if a JDK elsewhere is missed
        "win32" => {
            let vendors = ["Java", "Eclipse Adoptium", "Eclipse Foundation", "AdoptOpenJDK", "Amazon Corretto", "Microsoft", "Zulu", "BellSoft", "Semeru", "Temurin"];
            let mut dirs = vec![runtime];
            for pf in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
                if let Ok(base) = std::env::var(pf) {
                    dirs.extend(vendors.iter().map(|v| path_join(&base, v)));
                }
            }
            let mut seen = std::collections::HashSet::new();
            dirs.retain(|d| seen.insert(d.to_lowercase()));
            add(dir_discover(env, &dirs));
        }
        "darwin" => {
            add(dir_discover(env, &["/Library/Java/JavaVirtualMachines".into(), runtime]));
            let plug = "/Library/Internet Plug-Ins/JavaAppletPlugin.plugin".to_string();
            if exists(&java_exec_from_root(env, &plug)) {
                add(vec![plug]);
            }
        }
        // ponytail: fixed distro/SDKMAN dirs only; no PATH/`update-alternatives` scan
        "linux" => {
            let mut dirs: Vec<String> = ["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java", "/opt/java", "/opt/jdk"].map(Into::into).into();
            if let Ok(h) = std::env::var("HOME") {
                dirs.push(path_join(&h, ".sdkman/candidates/java"));
                dirs.push(path_join(&h, ".jdks"));
            }
            dirs.push(runtime);
            add(dir_discover(env, &dirs));
        }
        _ => {}
    }
    Ok(paths)
}

pub fn discover_best_jvm_installation(env: &Env, data_dir: &str, range: &str) -> R<Value> {
    let paths = validatable_java_paths(env, data_dir)?;
    best(env, &paths, range)
}

/// Renderer entry point: `op` and JSON args as the JS functions take them.
pub fn call(env: &Env, op: &str, args: &[Value]) -> R<Option<Value>> {
    let s = |i: usize| -> R<&str> {
        match args.get(i) {
            Some(Value::String(s)) => Ok(s.as_str()),
            _ => type_error("argument is not a string"),
        }
    };
    Ok(Some(match op {
        "javaExecFromRoot" => json!(java_exec_from_root(env, s(0)?)),
        "ensureJavaDirIsRoot" => json!(ensure_java_dir_is_root(env, s(0)?)),
        "isJavaExecPath" => json!(is_java_exec_path(env, s(0)?)),
        "validateSelectedJvm" => validate_selected_jvm(env, s(0)?, s(1)?)?,
        "discoverBestJvmInstallation" => discover_best_jvm_installation(env, s(0)?, s(1)?)?,
        "latestOpenJDK" => {
            let major = args.first().and_then(Value::as_i64).ok_or("TypeError: major is not a number")?;
            let dist = args.get(2).and_then(Value::as_str);
            latest_open_jdk(env, major, s(1)?, dist)?
        }
        "extractJdk" => json!(extract_jdk(env, s(0)?)?),
        "loadMojangLauncherData" => load_mojang_launcher_data(),
        other => return Err(format!("unknown java op {other}")),
    }))
}

fn get(url: &str, head: bool) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build().into();
    if head { agent.head(url).call() } else { agent.get(url).call() }
}

fn runtime_dir(env: &Env, data_dir: &str) -> String {
    path_join_all(&[data_dir, "runtime", &env.arch])
}

fn jdk_arch(env: &Env) -> &'static str {
    if env.arch == "arm64" { "aarch64" } else { "x64" }
}

/// `latestAdoptium`; `Null` is the JS `null` (any failure is logged and swallowed upstream too).
fn latest_adoptium(env: &Env, major: i64, data_dir: &str) -> Value {
    let os = match env.platform.as_str() { "win32" => "windows", "darwin" => "mac", o => o };
    let arch = jdk_arch(env);
    let url = format!("https://api.adoptium.net/v3/assets/latest/{major}/hotspot?vendor=eclipse");
    let Ok(mut r) = get(&url, false) else { return Value::Null };
    let Ok(body) = r.body_mut().read_json::<Value>() else { return Value::Null };
    let Some(hit) = body.as_array().and_then(|a| a.iter().find(|e| {
        e["version"]["major"].as_i64() == Some(major)
            && e["binary"]["os"] == os
            && e["binary"]["image_type"] == "jdk"
            && e["binary"]["architecture"] == arch
    })) else { return Value::Null };
    let pkg = &hit["binary"]["package"];
    let name = pkg["name"].as_str().unwrap_or_default();
    json!({ "url": pkg["link"], "size": pkg["size"], "id": name, "hash": pkg["checksum"], "algo": "sha256",
            "path": path_join_all(&[&runtime_dir(env, data_dir), name]) })
}

/// `latestCorretto`.
fn latest_corretto(env: &Env, major: i64, data_dir: &str) -> Value {
    let (os, ext) = match env.platform.as_str() {
        "win32" => ("windows", "zip"),
        "darwin" => ("macos", "tar.gz"),
        "linux" => ("linux", "tar.gz"),
        o => (o, "tar.gz"),
    };
    let file = format!("amazon-corretto-{major}-{}-{os}-jdk.{ext}", jdk_arch(env));
    let url = format!("https://corretto.aws/downloads/latest/{file}");
    let Ok(head) = get(&url, true) else { return Value::Null };
    let Ok(mut sum) = get(&format!("https://corretto.aws/downloads/latest_checksum/{file}"), false) else { return Value::Null };
    let Ok(hash) = sum.body_mut().read_to_string() else { return Value::Null };
    // ureq follows the redirect, so the resolved file name is the last URL segment, as in got.
    let size = head.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
    json!({ "url": url, "size": size, "id": file, "hash": hash, "algo": "md5",
            "path": path_join_all(&[&runtime_dir(env, data_dir), &file]) })
}

/// `latestOpenJDK(major, dataDir, distribution)`.
pub fn latest_open_jdk(env: &Env, major: i64, data_dir: &str, dist: Option<&str>) -> R<Value> {
    Ok(match dist {
        None if env.platform == "darwin" => latest_corretto(env, major, data_dir),
        None | Some("TEMURIN") => latest_adoptium(env, major, data_dir),
        Some("CORRETTO") => latest_corretto(env, major, data_dir),
        Some(d) => return Err(format!("Error: Unknown distribution '{d}'")),
    })
}

/// `loadMojangLauncherData`: `null` on any failure.
pub fn load_mojang_launcher_data() -> Value {
    get("https://launchermeta.mojang.com/mc/launcher.json", false)
        .ok()
        .and_then(|mut r| r.body_mut().read_json().ok())
        .unwrap_or(Value::Null)
}

/// `extractJdk`: unpack next to the archive, delete the archive, return the java executable of the
/// first top-level entry (`None` for an empty archive). A failed extraction is an error (the archive is kept).
pub fn extract_jdk(env: &Env, archive: &str) -> R<Option<String>> {
    let dir = Path::new(archive).parent().unwrap_or(Path::new("."));
    let root_of = |name: &str| java_exec_from_root(env, &path_join_all(&[&dir.to_string_lossy(), name.split('/').next().unwrap_or("")]));
    let io = |e: &dyn std::fmt::Display| format!("Error: {e}");
    if archive.ends_with("zip") {
        let mut z = zip::ZipArchive::new(std::fs::File::open(archive).map_err(|e| io(&e))?).map_err(|e| io(&e))?;
        let first = z.file_names().next().and_then(|n| n.ok()).map(|n| root_of(&n));
        z.extract(dir).map_err(|e| io(&e))?;
        let _ = std::fs::remove_file(archive);
        Ok(first)
    } else {
        let gz = flate2::read::GzDecoder::new(std::fs::File::open(archive).map_err(|e| io(&e))?);
        let mut t = tar::Archive::new(gz);
        let mut first = None;
        for e in t.entries().map_err(|e| io(&e))? {
            let mut e = e.map_err(|e| io(&e))?;
            if first.is_none() {
                first = Some(root_of(&e.path().map_err(|e| io(&e))?.to_string_lossy()));
            }
            e.unpack_in(dir).map_err(|e| io(&e))?;
        }
        std::fs::remove_file(archive).map_err(|e| io(&e))?;
        Ok(first)
    }
}

#[cfg(test)]
mod extract_tests {
    use super::*;
    #[test]
    fn extracts_tar_gz_and_returns_exec() {
        let d = std::env::temp_dir().join(format!("jdkx{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = d.join("jdk.tar.gz");
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&a).unwrap(), flate2::Compression::fast()));
        let mut h = tar::Header::new_gnu();
        h.set_size(2);
        h.set_cksum();
        b.append_data(&mut h, "jdk-21/bin/java", &b"hi"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
        let env = Env { platform: "linux".into(), arch: "x64".into() };
        let r = extract_jdk(&env, a.to_str().unwrap()).unwrap().unwrap();
        assert_eq!(r, d.join("jdk-21/bin/java").to_str().unwrap());
        assert!(Path::new(&r).exists() && !a.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
