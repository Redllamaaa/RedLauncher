//! Port of the former `dropinmodutil.js` (drop-in mods and shaderpacks).
//!
//! Notes: `readdirSync` is sorted bytewise (libuv uses `alphasort` in the C locale), so listings
//! are sorted the same way. `deleteDropinMod` used Electron's `shell.trashItem`; here it is the
//! `trash` crate. Paths use the POSIX `path.join` from `config::path_join` (Windows later).
use crate::config::path_join;
use regex::{Captures, Regex};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

type R<T> = Result<T, String>;

const DISABLED_EXT: &str = ".disabled";
const SETTINGS_FILES: [&str; 3] = ["options.txt", "optionsshaders.txt", "servers.dat"];
const SHADER_DIR: &str = "shaderpacks";
const SHADER_CONFIG: &str = "optionsshaders.txt";
// JS `.` excludes \n, \r,   and   (Rust's only excludes \n).
const DOT: &str = r"[^\n\r  ]";

fn mod_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(&format!(r"^({DOT}+(jar|zip|litemod))(?:\.(disabled))?$")).unwrap())
}
fn shader_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(&format!(r"^({DOT}+)\.zip$")).unwrap())
}
fn shader_option_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(&format!(r"shaderPack=({DOT}+)")).unwrap())
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

/// `fs.readdirSync`: names, sorted bytewise.
fn read_dir_sorted(dir: &str) -> R<Vec<String>> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(io)?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().to_string()))
        .collect::<Result<_, _>>()
        .map_err(io)?;
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    Ok(names)
}

/// `fs-extra` `moveSync`: refuses to overwrite, creates parent directories.
fn move_sync(src: &str, dest: &str) -> R<()> {
    if Path::new(dest).exists() {
        return Err("dest already exists.".into());
    }
    if let Some(parent) = Path::new(dest).parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    if fs::rename(src, dest).is_err() {
        // across devices: copy then remove
        fs::copy(src, dest).map_err(io)?;
        fs::remove_file(src).map_err(io)?;
    }
    Ok(())
}

pub fn validate_dir(dir: &str) -> R<()> {
    fs::create_dir_all(dir).map_err(io)
}

pub fn scan_for_dropin_mods(mods_dir: &str, version: &str) -> R<Vec<Value>> {
    let mut found = Vec::new();
    if Path::new(mods_dir).exists() {
        let mod_candidates = read_dir_sorted(mods_dir)?;
        let version_dir = path_join(mods_dir, version);
        let ver_candidates = if Path::new(&version_dir).exists() { read_dir_sorted(&version_dir)? } else { Vec::new() };
        for (prefix, files) in [(None, &mod_candidates), (Some(version), &ver_candidates)] {
            for file in files {
                if let Some(m) = mod_re().captures(file) {
                    found.push(json!({
                        "fullName": match prefix { Some(v) => path_join(v, &m[0]), None => m[0].to_string() },
                        "name": &m[1],
                        "ext": &m[2],
                        "disabled": m.get(3).is_some(),
                    }));
                }
            }
        }
    }
    Ok(found)
}

/// `files` are `{name, path}` (what a dropped `File` carried in Electron).
pub fn add_dropin_mods(files: &[Value], mods_dir: &str) -> R<()> {
    validate_dir(mods_dir)?;
    for f in files {
        let name = f["name"].as_str().ok_or("TypeError")?;
        if mod_re().is_match(name) {
            move_sync(f["path"].as_str().ok_or("TypeError")?, &path_join(mods_dir, name))?;
        }
    }
    Ok(())
}

/// `{result, error}` like the main process handler returned.
pub fn delete_dropin_mod(mods_dir: &str, full_name: &str) -> Value {
    match trash::delete(path_join(mods_dir, full_name)) {
        Ok(()) => json!({ "result": true }),
        Err(e) => json!({ "result": false, "error": e.to_string() }),
    }
}

pub fn toggle_dropin_mod(mods_dir: &str, full_name: &str, enable: bool) -> R<()> {
    let old = path_join(mods_dir, full_name);
    let new_name = if enable {
        // `substring(0, indexOf(".disabled"))`: indexOf -1 gives "" (an enabled mod "enabled" again)
        full_name.find(DISABLED_EXT).map_or("", |i| &full_name[..i]).to_string()
    } else {
        format!("{full_name}{DISABLED_EXT}")
    };
    fs::rename(old, path_join(mods_dir, &new_name)).map_err(io)
}

pub fn is_dropin_mod_enabled(full_name: &str) -> bool {
    !full_name.ends_with(DISABLED_EXT)
}

pub fn scan_for_shaderpacks(instance_dir: &str) -> R<Vec<Value>> {
    let shader_dir = path_join(instance_dir, SHADER_DIR);
    let mut packs = vec![json!({ "fullName": "OFF", "name": "Off (Default)" })];
    if Path::new(&shader_dir).exists() {
        for file in read_dir_sorted(&shader_dir)? {
            if let Some(m) = shader_re().captures(&file) {
                packs.push(json!({ "fullName": &m[0], "name": &m[1] }));
            }
        }
    }
    Ok(packs)
}

/// Resource packs are `.zip` files or unpacked folders in `resourcepacks/`.
pub fn scan_for_resourcepacks(instance_dir: &str) -> R<Vec<Value>> {
    let dir = path_join(instance_dir, "resourcepacks");
    if !Path::new(&dir).exists() {
        return Ok(Vec::new());
    }
    Ok(read_dir_sorted(&dir)?
        .into_iter()
        .filter(|n| n.ends_with(".zip") || Path::new(&path_join(&dir, n)).is_dir())
        .map(|n| json!({ "name": n.strip_suffix(".zip").unwrap_or(&n) }))
        .collect())
}

pub fn get_enabled_shaderpack(instance_dir: &str) -> R<String> {
    validate_dir(instance_dir)?;
    let options = path_join(instance_dir, SHADER_CONFIG);
    if Path::new(&options).exists() {
        let buf = String::from_utf8_lossy(&fs::read(&options).map_err(io)?).to_string();
        if let Some(m) = shader_option_re().captures(&buf) {
            return Ok(m[1].to_string());
        }
        eprintln!("WARNING: Shaderpack regex failed.");
    }
    Ok("OFF".into())
}

/// JS `String.prototype.replace` replacement patterns for a one-group regex match.
fn expand_js_replacement(rep: &str, caps: &Captures, haystack: &str) -> String {
    let whole = caps.get(0).unwrap();
    let groups = caps.len() - 1;
    let mut out = String::new();
    let b = rep.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'$' || i + 1 >= b.len() {
            let ch = rep[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        match b[i + 1] {
            b'$' => { out.push('$'); i += 2; }
            b'&' => { out.push_str(whole.as_str()); i += 2; }
            b'`' => { out.push_str(&haystack[..whole.start()]); i += 2; }
            b'\'' => { out.push_str(&haystack[whole.end()..]); i += 2; }
            d if d.is_ascii_digit() => {
                let one = (d - b'0') as usize;
                let two = b.get(i + 2).filter(|c| c.is_ascii_digit()).map(|c| one * 10 + (c - b'0') as usize);
                let (n, len) = match two {
                    Some(n) if (1..=groups).contains(&n) => (Some(n), 3),
                    _ if (1..=groups).contains(&one) => (Some(one), 2),
                    _ => (None, 0),
                };
                match n {
                    Some(n) => { out.push_str(caps.get(n).map_or("", |m| m.as_str())); i += len; }
                    None => { out.push('$'); i += 1; }
                }
            }
            _ => { out.push('$'); i += 1; }
        }
    }
    out
}

pub fn set_enabled_shaderpack(instance_dir: &str, pack: &str) -> R<()> {
    validate_dir(instance_dir)?;
    let options = path_join(instance_dir, SHADER_CONFIG);
    let replacement = format!("shaderPack={pack}");
    let buf = if Path::new(&options).exists() {
        let text = String::from_utf8_lossy(&fs::read(&options).map_err(io)?).to_string();
        match shader_option_re().captures(&text) {
            Some(caps) => {
                let m = caps.get(0).unwrap();
                format!("{}{}{}", &text[..m.start()], expand_js_replacement(&replacement, &caps, &text), &text[m.end()..])
            }
            None => text,
        }
    } else {
        replacement
    };
    fs::write(options, buf).map_err(io)
}

pub fn add_shaderpacks(files: &[Value], instance_dir: &str) -> R<()> {
    let p = path_join(instance_dir, SHADER_DIR);
    validate_dir(&p)?;
    for f in files {
        let name = f["name"].as_str().ok_or("TypeError")?;
        if shader_re().is_match(name) {
            move_sync(f["path"].as_str().ok_or("TypeError")?, &path_join(&p, name))?;
        }
    }
    Ok(())
}

/// Recursive copy that never overwrites and skips symlinks. Returns false if `dest` already existed.
fn copy_tree(src: &Path, dest: &Path) -> R<bool> {
    if dest.exists() {
        return Ok(false);
    }
    if src.is_dir() {
        fs::create_dir_all(dest).map_err(io)?;
        for e in fs::read_dir(src).map_err(io)? {
            let e = e.map_err(io)?;
            if !e.file_type().map_err(io)?.is_symlink() {
                copy_tree(&e.path(), &dest.join(e.file_name()))?;
            }
        }
    } else {
        fs::copy(src, dest).map_err(io)?;
    }
    Ok(true)
}

/// One-off import of resourcepacks / shaderpacks / saves / settings files from a `.minecraft` or Modrinth instance folder.
pub fn import_from(src_dir: &str, instance_dir: &str, kinds: &[Value]) -> R<Value> {
    let (mut copied, mut skipped) = (0, 0);
    for k in kinds {
        let k = k.as_str().ok_or("TypeError")?;
        let from = Path::new(src_dir).join(k);
        if SETTINGS_FILES.contains(&k) {
            // Settings overwrite the instance's own copy.
            if from.is_file() {
                fs::create_dir_all(instance_dir).map_err(io)?;
                fs::copy(&from, Path::new(instance_dir).join(k)).map_err(io)?;
                copied += 1;
            }
            continue;
        }
        if !["resourcepacks", "shaderpacks", "saves"].contains(&k) {
            return Err(format!("unknown import kind {k}"));
        }
        if !from.is_dir() {
            continue;
        }
        let to = Path::new(instance_dir).join(k);
        fs::create_dir_all(&to).map_err(io)?;
        for e in fs::read_dir(&from).map_err(io)? {
            let e = e.map_err(io)?;
            if e.file_type().map_err(io)?.is_symlink() {
                continue;
            }
            if copy_tree(&e.path(), &to.join(e.file_name()))? { copied += 1 } else { skipped += 1 }
        }
    }
    Ok(json!({ "copied": copied, "skipped": skipped }))
}

/// Dispatch by the JS method name. `Ok(None)` is JS `undefined`.
pub fn call(op: &str, a: &[Value]) -> R<Option<Value>> {
    let s = |i: usize| a.get(i).and_then(Value::as_str).ok_or_else(|| "TypeError".to_string());
    let files = |i: usize| a.get(i).and_then(Value::as_array).cloned().ok_or_else(|| "TypeError".to_string());
    match op {
        "validateDir" => validate_dir(s(0)?).map(|_| None),
        "scanForDropinMods" => scan_for_dropin_mods(s(0)?, s(1)?).map(|v| Some(Value::Array(v))),
        "addDropinMods" => add_dropin_mods(&files(0)?, s(1)?).map(|_| None),
        "deleteDropinMod" => Ok(Some(delete_dropin_mod(s(0)?, s(1)?))),
        "toggleDropinMod" => toggle_dropin_mod(s(0)?, s(1)?, a.get(2).and_then(Value::as_bool).unwrap_or(false)).map(|_| None),
        "isDropinModEnabled" => Ok(Some(json!(is_dropin_mod_enabled(s(0)?)))),
        "scanForShaderpacks" => scan_for_shaderpacks(s(0)?).map(|v| Some(Value::Array(v))),
        "scanForResourcepacks" => scan_for_resourcepacks(s(0)?).map(|v| Some(Value::Array(v))),
        "getEnabledShaderpack" => get_enabled_shaderpack(s(0)?).map(|v| Some(json!(v))),
        "setEnabledShaderpack" => set_enabled_shaderpack(s(0)?, s(1)?).map(|_| None),
        "addShaderpacks" => add_shaderpacks(&files(0)?, s(1)?).map(|_| None),
        "importFrom" => import_from(s(0)?, s(1)?, &files(2)?).map(Some),
        other => Err(format!("unknown dropin op {other}")),
    }
}
