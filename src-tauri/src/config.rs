//! Port of the former `configmanager.js`. Checked against Node-recorded scenarios in
//! `tests/config_golden.rs` (return values and the saved `config.json` text, byte for byte).
//!
//! The config is a `serde_json::Value` tree (`preserve_order`), like the JS object, so unknown
//! keys survive and key order is stable. Errors are JS `TypeError`s: reading through a missing
//! or null parent throws, while writing through a primitive silently does nothing (sloppy mode).
//!
//! Known deviations (none reachable with a config this launcher wrote itself):
//! - Aliasing with the defaults is reproduced for edits made through `set` (the only path
//!   that `def = true` reads see). Edits made by the account, mod-config and java-config
//!   methods are not mirrored into the defaults; nothing reads defaults for those.
//! - A config file whose top level is an array, or numbers >= 1e21 from `parseInt`.
//! - Integer-like account ids would be reordered by JS objects; UUIDs never are.
use serde_json::{json, Map, Number, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub type R<T> = Result<T, String>;
const TYPE_ERROR: &str = "TypeError";
const GIB: f64 = 1_073_741_824.0;

pub struct ConfigManager {
    launcher_dir: PathBuf,
    config_path: PathBuf,
    legacy_path: PathBuf,
    first_launch: bool,
    total_mem: f64,
    default: Value,
    config: Option<Value>,
    /// JS did `config = DEFAULT_CONFIG` (same object): edits then also change the defaults.
    aliased: bool,
    /// Paths of the loaded config that are the same JS object as in the defaults.
    shared: Vec<Vec<String>>,
}

// ---------- JS semantics helpers ----------

pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | '\u{20}' | '\u{a0}' | '\u{1680}'
            | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// `String.prototype.trim` (differs from Rust's: includes U+FEFF, excludes U+0085).
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// A JS number as JSON: integral values stay integers (`2`, not `2.0`).
pub fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Value::from(n as i64)
    } else {
        Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
    }
}

pub fn js_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e21 => format!("{}", f as i128),
            Some(f) => format!("{f}"),
            None => n.to_string(),
        },
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

/// `Number.parseInt(x)` for a JSON value; `None` is NaN.
pub fn js_parse_int(v: &Value) -> Option<f64> {
    let s = match v {
        Value::Number(n) => {
            let f = n.as_f64()?;
            if f != 0.0 && (f.abs() >= 1e21 || f.abs() < 1e-6) {
                // JS stringifies these in exponent form; parseInt reads the mantissa's integer part.
                format!("{f:e}")
            } else {
                return Some(f.trunc() + 0.0);
            }
        }
        other => js_to_string(other),
    };
    let t = s.trim_start_matches(is_js_space);
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (radix, digits) = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(r) => (16, r),
        None => (10, t),
    };
    let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let mut val = 0f64;
    for c in digits[..end].chars() {
        val = val * radix as f64 + c.to_digit(radix).unwrap() as f64;
    }
    Some(if neg { -val } else { val } + 0.0)
}

/// Node's `path.join` on POSIX (normalizes `.`, `..` and repeated slashes).
pub fn path_join(a: &str, b: &str) -> String {
    let joined = if a.is_empty() { b.to_string() } else { format!("{a}/{b}") };
    let abs = joined.starts_with('/');
    let trailing = joined.ends_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if matches!(out.last(), Some(l) if *l != "..") {
                    out.pop();
                } else if !abs {
                    out.push("..");
                }
            }
            s => out.push(s),
        }
    }
    let mut r = out.join("/");
    if abs {
        r.insert(0, '/');
    }
    if r.is_empty() {
        r = if abs { "/".into() } else { ".".into() };
    }
    if trailing && !r.ends_with('/') {
        r.push('/');
    }
    r
}

/// JS `Number(string)` (StringToNumber); `None` is NaN.
pub fn js_number(s: &str) -> Option<f64> {
    use regex::Regex;
    use std::sync::OnceLock;
    static DEC: OnceLock<Regex> = OnceLock::new();
    let t = s.trim_matches(is_js_space);
    if t.is_empty() {
        return Some(0.0);
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(rest) = t.strip_prefix(prefix) {
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return None;
            }
            return Some(rest.chars().fold(0f64, |a, c| a * radix as f64 + c.to_digit(radix).unwrap() as f64));
        }
    }
    match t {
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    let dec = DEC.get_or_init(|| Regex::new(r"^[+-]?(\d+\.?\d*([eE][+-]?\d+)?|\.\d+([eE][+-]?\d+)?)$").unwrap());
    if dec.is_match(t) {
        t.parse::<f64>().ok()
    } else {
        None
    }
}

/// Node's `path.join(...parts)`: empty parts are skipped; no parts gives ".".
pub fn path_join_all(parts: &[&str]) -> String {
    let mut it = parts.iter().filter(|p| !p.is_empty());
    let Some(first) = it.next() else { return ".".into() };
    it.fold(path_join("", first), |acc, p| path_join(&acc, p))
}

fn get_path<'a>(root: &'a Value, path: &[&str]) -> R<Option<&'a Value>> {
    let mut cur = Some(root);
    for k in path {
        cur = match cur {
            None | Some(Value::Null) => return Err(TYPE_ERROR.into()),
            Some(Value::Object(m)) => m.get(*k),
            Some(Value::Array(a)) => k.parse::<usize>().ok().and_then(|i| a.get(i)),
            Some(_) => None,
        };
    }
    Ok(cur)
}

fn set_path(root: &mut Value, path: &[&str], val: Value) -> R<()> {
    let (leaf, parents) = path.split_last().expect("non-empty path");
    let mut cur = root;
    for k in parents {
        match cur {
            Value::Object(m) => match m.get_mut(*k) {
                None | Some(Value::Null) => return Err(TYPE_ERROR.into()),
                Some(v) => cur = v,
            },
            Value::Null => return Err(TYPE_ERROR.into()),
            _ => return Ok(()), // write to a primitive: silently ignored
        }
    }
    match cur {
        Value::Object(m) => {
            m.insert((*leaf).to_string(), val);
            Ok(())
        }
        Value::Null => Err(TYPE_ERROR.into()),
        _ => Ok(()),
    }
}

/// `validateKeySet(src, dest)`: give `dest` every key `src` has; recurse into plain objects.
/// A key copied from `src` is a JS *reference*, so its path goes into `shared`: later edits under
/// it also change the defaults (see `ConfigManager::set`).
fn validate_key_set(src: &Value, mut dest: Value, prefix: &mut Vec<String>, shared: &mut Vec<Vec<String>>) -> R<Value> {
    const BLACKLIST: [&str; 2] = ["authenticationDatabase", "javaConfig"];
    let Value::Object(src_map) = src else { return Ok(dest) };
    if dest.is_null() {
        return Err(TYPE_ERROR.into());
    }
    let Value::Object(dest_map) = &mut dest else { return Ok(dest) };
    for (k, sv) in src_map {
        match dest_map.get(k) {
            None => {
                dest_map.insert(k.clone(), sv.clone());
                if sv.is_object() || sv.is_array() {
                    // only objects are shared by reference; primitives are copied by value
                    let mut p = prefix.clone();
                    p.push(k.clone());
                    shared.push(p);
                }
            }
            Some(_) if sv.is_object() && !BLACKLIST.contains(&k.as_str()) => {
                let slot = dest_map.get_mut(k).expect("checked above");
                let cur = std::mem::take(slot);
                prefix.push(k.clone());
                let r = validate_key_set(sv, cur, prefix, shared);
                prefix.pop();
                *slot = r?; // `destObj[k] = ...` keeps the key's position
            }
            Some(_) => {}
        }
    }
    Ok(dest)
}

impl ConfigManager {
    /// `sys_root` is `APPDATA || $HOME` (macOS: `$HOME/Library/Application Support`).
    pub fn new(launcher_dir: &Path, sys_root: &Path, total_mem: u64) -> Self {
        let data_path = sys_root.join(".redlauncher");
        let config_path = launcher_dir.join("config.json");
        let legacy_path = data_path.join("config.json");
        let first_launch = !config_path.exists() && !legacy_path.exists();
        let data_dir = data_path.to_string_lossy().to_string();
        let default = json!({
            "settings": {
                "game": {
                    "resWidth": 1280, "resHeight": 720, "fullscreen": false,
                    "autoConnect": true, "CloseOnLaunch": false, "launchDetached": true
                },
                "launcher": { "allowPrerelease": false, "dataDirectory": data_dir }
            },
            "newsCache": { "date": null, "content": null, "dismissed": false },
            "clientToken": null,
            "selectedServer": null,
            "selectedAccount": null,
            "authenticationDatabase": {},
            "modConfigurations": [],
            "javaConfig": {}
        });
        Self {
            launcher_dir: launcher_dir.to_path_buf(),
            config_path,
            legacy_path,
            first_launch,
            total_mem: total_mem as f64,
            default,
            config: None,
            aliased: false,
            shared: Vec::new(),
        }
    }

    // ---------- persistence ----------

    // ---------- token storage ----------
    // Account tokens go to the OS keychain; the file keeps `"keychain": true` in their place.
    // With no keychain (headless Linux, say) they stay in the file, as before.

    fn secret_entry(uuid: &str) -> Option<keyring::Entry> {
        if cfg!(test) || std::env::var_os("RL_NO_KEYCHAIN").is_some() {
            return None; // tests must not touch the real keychain
        }
        keyring::Entry::new("RedLauncher", uuid).ok()
    }

    /// The config with every account's tokens moved to the keychain (where that worked).
    fn without_tokens(&self, cfg: &Value) -> Value {
        let mut out = cfg.clone();
        if let Some(Value::Object(db)) = out.get_mut("authenticationDatabase") {
            for (uuid, acc) in db.iter_mut() {
                let Some(a) = acc.as_object_mut() else { continue };
                if a.get("keychain") == Some(&json!(true)) && a.get("accessToken") == Some(&json!("")) {
                    continue;
                }
                let blob = json!({ "accessToken": a.get("accessToken"), "microsoft": a.get("microsoft") }).to_string();
                if Self::secret_entry(uuid).is_some_and(|e| e.set_password(&blob).is_ok()) {
                    a.insert("accessToken".into(), json!(""));
                    if let Some(Value::Object(ms)) = a.get_mut("microsoft") {
                        ms.insert("access_token".into(), json!(""));
                        ms.insert("refresh_token".into(), json!(""));
                    }
                    a.insert("keychain".into(), json!(true));
                }
            }
        }
        out
    }

    /// Puts tokens back from the keychain; an account whose entry is gone is dropped (it must sign in again).
    fn restore_tokens(&mut self) -> R<()> {
        let lost: Vec<String> = {
            let db = self.db_mut()?;
            let mut lost = Vec::new();
            for (uuid, acc) in db.iter_mut() {
                let Some(a) = acc.as_object_mut() else { continue };
                if a.remove("keychain") != Some(json!(true)) {
                    continue;
                }
                let blob = Self::secret_entry(uuid).and_then(|e| e.get_password().ok()).and_then(|b| serde_json::from_str::<Value>(&b).ok());
                match blob {
                    Some(b) => {
                        a.insert("accessToken".into(), b["accessToken"].clone());
                        if let (Some(Value::Object(ms)), Some(Value::Object(src))) = (a.get_mut("microsoft"), b.get("microsoft")) {
                            for k in ["access_token", "refresh_token"] {
                                ms.insert(k.into(), src.get(k).cloned().unwrap_or(Value::Null));
                            }
                        }
                    }
                    None => lost.push(uuid.clone()),
                }
            }
            lost
        };
        for uuid in lost {
            self.remove_auth_account(&uuid)?;
        }
        Ok(())
    }

    pub fn save(&self) -> R<()> {
        let cfg = &self.without_tokens(self.cfg()?);
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        serde::Serialize::serialize(cfg, &mut ser).map_err(|e| e.to_string())?;
        // Tokens live in here: write beside the file, then rename, so a crash cannot leave half a config.
        let tmp = self.config_path.with_extension("json.tmp");
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut f, &buf).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.config_path).map_err(|e| e.to_string())
    }

    pub fn load(&mut self) -> R<()> {
        let mut do_load = true;
        if !self.config_path.exists() {
            fs::create_dir_all(self.config_path.parent().unwrap()).map_err(|e| e.to_string())?;
            if self.legacy_path.exists() {
                if fs::rename(&self.legacy_path, &self.config_path).is_err() {
                    fs::copy(&self.legacy_path, &self.config_path).map_err(|e| e.to_string())?;
                    fs::remove_file(&self.legacy_path).map_err(|e| e.to_string())?;
                }
            } else {
                do_load = false;
                self.use_defaults();
                self.save()?;
            }
        }
        if do_load {
            let parsed = fs::read_to_string(&self.config_path)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok());
            match parsed {
                Some(v) => {
                    let mut shared = Vec::new();
                    let validated = validate_key_set(&self.default, v, &mut Vec::new(), &mut shared)?;
                    self.config = Some(validated);
                    self.aliased = false;
                    self.shared = shared;
                    self.drop_non_microsoft_accounts()?;
                    self.restore_tokens()?;
                    self.save()?;
                }
                None => {
                    // malformed or unreadable: start over from the defaults
                    fs::create_dir_all(self.config_path.parent().unwrap()).map_err(|e| e.to_string())?;
                    self.use_defaults();
                    self.save()?;
                }
            }
        }
        Ok(())
    }

    fn use_defaults(&mut self) {
        self.config = Some(self.default.clone());
        self.aliased = true;
        self.shared.clear();
    }

    /// The whole config tree (a copy).
    pub fn snapshot(&self) -> R<Value> {
        self.cfg().cloned()
    }

    pub fn is_loaded(&self) -> bool {
        self.config.is_some()
    }
    pub fn is_first_launch(&self) -> bool {
        self.first_launch
    }
    pub fn get_launcher_directory(&self) -> String {
        self.launcher_dir.to_string_lossy().to_string()
    }
    pub fn get_temp_native_folder(&self) -> &'static str {
        "WCNatives"
    }

    fn cfg(&self) -> R<&Value> {
        self.config.as_ref().ok_or_else(|| TYPE_ERROR.to_string())
    }
    fn cfg_mut(&mut self) -> R<&mut Value> {
        self.config.as_mut().ok_or_else(|| TYPE_ERROR.to_string())
    }

    // ---------- generic reads/writes (the JS getters/setters are thin wrappers) ----------

    /// Read `config.<path>`, or `DEFAULT_CONFIG.<path>` when `def` (aliased to config on first launch).
    pub fn get(&self, path: &[&str], def: bool) -> R<Option<Value>> {
        let root = if def && !self.aliased { &self.default } else { self.cfg()? };
        Ok(get_path(root, path)?.cloned())
    }

    pub fn set(&mut self, path: &[&str], v: Value) -> R<()> {
        let aliased = self.aliased;
        if aliased || self.shared.iter().any(|p| path.len() >= p.len() && p.iter().zip(path).all(|(a, b)| a == b)) {
            // the defaults are the same object as (this part of) the config
            let _ = set_path(&mut self.default, path, v.clone());
        }
        set_path(self.cfg_mut()?, path, v)
    }

    // ---------- derived paths ----------

    pub fn get_data_directory(&self, def: bool) -> R<Option<Value>> {
        self.get(&["settings", "launcher", "dataDirectory"], def)
    }

    fn data_dir_string(&self) -> R<String> {
        match self.get_data_directory(false)? {
            Some(Value::String(s)) => Ok(s),
            _ => Err(TYPE_ERROR.into()), // path.join with a non-string
        }
    }
    pub fn get_common_directory(&self) -> R<String> {
        Ok(path_join(&self.data_dir_string()?, "common"))
    }
    pub fn get_instance_directory(&self) -> R<String> {
        Ok(path_join(&self.data_dir_string()?, "instances"))
    }

    /// `getSelectedServer(def)` returns `DEFAULT_CONFIG.clientToken` (null) for `def`: a bug kept.
    pub fn get_selected_server(&self, def: bool) -> R<Option<Value>> {
        if def {
            self.get(&["clientToken"], true)
        } else {
            self.get(&["selectedServer"], false)
        }
    }

    // ---------- game settings with validation ----------

    pub fn set_game_dimension(&mut self, key: &str, v: &Value) -> R<()> {
        let n = js_parse_int(v).map(num).unwrap_or(Value::Null); // NaN -> null in JSON
        self.set(&["settings", "game", key], n)
    }

    pub fn validate_dimension(v: &Value) -> bool {
        matches!(js_parse_int(v), Some(n) if n.is_finite() && n.fract() == 0.0 && n >= 0.0)
    }

    // ---------- RAM ----------

    pub fn get_absolute_min_ram(&self, ram: &Value) -> Value {
        match ram.get("minimum").filter(|m| !m.is_null()) {
            Some(m) => num(m.as_f64().unwrap_or(f64::NAN) / 1024.0),
            None => num(if self.total_mem >= 6.0 * GIB { 3.0 } else { 2.0 }),
        }
    }

    pub fn get_absolute_max_ram(&self) -> Value {
        let mem = self.total_mem;
        let g_t16 = mem - 16.0 * GIB;
        let reserved = if g_t16 > 0.0 { (g_t16 / 8.0).trunc() + 16.0 * GIB / 4.0 } else { mem / 4.0 };
        num(((mem - reserved) / GIB).floor())
    }

    fn resolve_selected_ram(&self, ram: &Value) -> String {
        match ram.get("recommended").filter(|r| !r.is_null()) {
            Some(r) => format!("{}M", js_to_string(r)),
            None if self.total_mem >= 8.0 * GIB => "4G".into(),
            None if self.total_mem >= 6.0 * GIB => "3G".into(),
            None => "2G".into(),
        }
    }

    // ---------- accounts ----------

    fn db(&self) -> R<&Value> {
        get_path(self.cfg()?, &["authenticationDatabase"])?.ok_or_else(|| TYPE_ERROR.to_string())
    }
    fn db_mut(&mut self) -> R<&mut Map<String, Value>> {
        match self.cfg_mut()?.get_mut("authenticationDatabase") {
            Some(Value::Object(m)) => Ok(m),
            _ => Err(TYPE_ERROR.into()),
        }
    }
    fn account_mut(&mut self, uuid: &str) -> R<&mut Value> {
        match self.db_mut()?.get_mut(uuid) {
            Some(v) if !v.is_null() => Ok(v),
            _ => Err(TYPE_ERROR.into()),
        }
    }

    pub fn get_auth_account(&self, uuid: &str) -> R<Option<Value>> {
        Ok(self.db()?.get(uuid).cloned())
    }

    pub fn update_microsoft_auth_account(
        &mut self, uuid: &str, access_token: Value, ms_access: Value, ms_refresh: Value, ms_expires: Value, mc_expires: Value,
    ) -> R<Value> {
        let acc = self.account_mut(uuid)?;
        set_path(acc, &["accessToken"], access_token)?;
        set_path(acc, &["expiresAt"], mc_expires)?;
        set_path(acc, &["microsoft", "access_token"], ms_access)?;
        set_path(acc, &["microsoft", "refresh_token"], ms_refresh)?;
        set_path(acc, &["microsoft", "expires_at"], ms_expires)?;
        Ok(acc.clone())
    }

    pub fn add_microsoft_auth_account(
        &mut self, uuid: &str, access_token: Value, name: &str, mc_expires: Value, ms_access: Value, ms_refresh: Value, ms_expires: Value,
    ) -> R<Value> {
        self.set(&["selectedAccount"], json!(uuid))?;
        let acc = json!({
            "type": "microsoft", "accessToken": access_token, "username": js_trim(name),
            "uuid": js_trim(uuid), "displayName": js_trim(name), "expiresAt": mc_expires,
            "microsoft": { "access_token": ms_access, "refresh_token": ms_refresh, "expires_at": ms_expires }
        });
        self.db_mut()?.insert(uuid.to_string(), acc.clone());
        Ok(acc)
    }

    pub fn remove_auth_account(&mut self, uuid: &str) -> R<bool> {
        if self.db()?.get(uuid).map_or(true, Value::is_null) {
            return Ok(false);
        }
        self.db_mut()?.shift_remove(uuid);
        if let Some(e) = Self::secret_entry(uuid) {
            let _ = e.delete_credential();
        }
        if get_path(self.cfg()?, &["selectedAccount"])? == Some(&json!(uuid)) {
            let first = self.db_mut()?.keys().next().cloned();
            match first {
                Some(k) => self.set(&["selectedAccount"], json!(k))?,
                None => {
                    self.set(&["selectedAccount"], Value::Null)?;
                    self.set(&["clientToken"], Value::Null)?;
                }
            }
        }
        Ok(true)
    }

    /// The Mojang (Yggdrasil) login no longer exists: forget accounts saved by older versions.
    fn drop_non_microsoft_accounts(&mut self) -> R<()> {
        let old: Vec<String> = self.db()?.as_object().into_iter().flatten().filter(|(_, a)| a["type"] != "microsoft").map(|(k, _)| k.clone()).collect();
        for uuid in old {
            self.remove_auth_account(&uuid)?;
        }
        Ok(())
    }

    pub fn get_selected_account(&self) -> R<Option<Value>> {
        let key = js_to_string(get_path(self.cfg()?, &["selectedAccount"])?.unwrap_or(&Value::Null));
        Ok(self.db()?.get(&key).cloned())
    }

    pub fn set_selected_account(&mut self, uuid: &str) -> R<Option<Value>> {
        let acc = self.db()?.get(uuid).cloned();
        if acc.as_ref().map_or(false, |a| !a.is_null()) {
            self.set(&["selectedAccount"], json!(uuid))?;
        }
        Ok(acc)
    }

    // ---------- mod configurations ----------

    pub fn get_mod_configuration(&self, serverid: &str) -> R<Value> {
        if let Some(Value::Array(cfgs)) = get_path(self.cfg()?, &["modConfigurations"])? {
            for c in cfgs {
                match get_path(c, &["id"])? {
                    Some(Value::String(id)) if id == serverid => return Ok(c.clone()),
                    _ => {}
                }
            }
        }
        Ok(Value::Null)
    }

    pub fn set_mod_configuration(&mut self, serverid: &str, configuration: Value) -> R<()> {
        let Some(Value::Array(cfgs)) = self.cfg_mut()?.get_mut("modConfigurations") else {
            return Err(TYPE_ERROR.into());
        };
        for c in cfgs.iter_mut() {
            if get_path(c, &["id"])? == Some(&json!(serverid)) {
                *c = configuration;
                return Ok(());
            }
        }
        cfgs.push(configuration);
        Ok(())
    }

    // ---------- java ----------

    fn default_java_config(&self, effective: &Value, ram: &Value) -> Value {
        let major = effective.get("suggestedMajor").and_then(Value::as_f64).unwrap_or(f64::NAN);
        let opts: &[&str] = if major > 17.0 {
            &["-XX:+UseCompactObjectHeaders", "-XX:+AlwaysPreTouch", "-XX:+UseStringDeduplication", "-XX:+UseZGC"]
        } else if major > 8.0 {
            &[
                "-XX:+UnlockExperimentalVMOptions", "-XX:+UseG1GC", "-XX:G1NewSizePercent=20",
                "-XX:G1ReservePercent=20", "-XX:MaxGCPauseMillis=50", "-XX:G1HeapRegionSize=32M",
            ]
        } else {
            &["-XX:+UseConcMarkSweepGC", "-XX:+CMSIncrementalMode", "-XX:-UseAdaptiveSizePolicy", "-Xmn128M"]
        };
        let r = self.resolve_selected_ram(ram);
        json!({ "minRAM": r, "maxRAM": r, "executable": null, "jvmOptions": opts })
    }

    pub fn ensure_java_config(&mut self, serverid: &str, effective: &Value, ram: &Value) -> R<()> {
        let default = self.default_java_config(effective, ram);
        match self.cfg_mut()?.get_mut("javaConfig") {
            Some(Value::Object(m)) => {
                if !m.contains_key(serverid) {
                    m.insert(serverid.to_string(), default);
                }
                Ok(())
            }
            _ => Err(TYPE_ERROR.into()),
        }
    }

    pub fn get_java(&self, serverid: &str, key: &str) -> R<Option<Value>> {
        let jc = get_path(self.cfg()?, &["javaConfig", serverid])?;
        Ok(get_path(jc.ok_or_else(|| TYPE_ERROR.to_string())?, &[key])?.cloned())
    }

    pub fn set_java(&mut self, serverid: &str, key: &str, v: Value) -> R<()> {
        match self.cfg_mut()?.get_mut("javaConfig").and_then(|j| j.get_mut(serverid)) {
            Some(Value::Object(m)) => {
                m.insert(key.to_string(), v);
                Ok(())
            }
            Some(Value::Null) | None => Err(TYPE_ERROR.into()),
            Some(_) => Ok(()),
        }
    }
}

// ---------- dispatch by JS method name ----------

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// Dispatch a call by its JS method name (the renderer's `ConfigManager.<op>(...args)`).
/// `Ok(None)` is JS `undefined`. Unknown ops and missing arguments are errors, not panics.
pub fn call(cm: &mut ConfigManager, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let mut padded = args.to_vec();
    padded.resize(padded.len().max(7), Value::Null); // JS: missing arguments are `undefined`
    let a = &padded[..];
    let b = |i: usize| a.get(i).and_then(Value::as_bool).unwrap_or(false);
    let some = |v: Value| Ok(Some(v));
    let g = |cm: &ConfigManager, p: &[&str]| cm.get(p, b(0));
    match op {
        "getGameWidth" => g(cm, &["settings", "game", "resWidth"]),
        "getGameHeight" => g(cm, &["settings", "game", "resHeight"]),
        "getFullscreen" => g(cm, &["settings", "game", "fullscreen"]),
        "getCloseOnLaunch" => g(cm, &["settings", "game", "CloseOnLaunch"]),
        "getAutoConnect" => g(cm, &["settings", "game", "autoConnect"]),
        "getLaunchDetached" => g(cm, &["settings", "game", "launchDetached"]),
        "getAllowPrerelease" => g(cm, &["settings", "launcher", "allowPrerelease"]),
        "getDataDirectory" => cm.get_data_directory(b(0)),
        "setGameWidth" => cm.set_game_dimension("resWidth", &a[0]).map(|_| None),
        "setGameHeight" => cm.set_game_dimension("resHeight", &a[0]).map(|_| None),
        "validateGameWidth" | "validateGameHeight" => some(json!(ConfigManager::validate_dimension(&a[0]))),
        "setFullscreen" => cm.set(&["settings", "game", "fullscreen"], a[0].clone()).map(|_| None),
        "setCloseOnLaunch" => cm.set(&["settings", "game", "CloseOnLaunch"], a[0].clone()).map(|_| None),
        "setAutoConnect" => cm.set(&["settings", "game", "autoConnect"], a[0].clone()).map(|_| None),
        "setLaunchDetached" => cm.set(&["settings", "game", "launchDetached"], a[0].clone()).map(|_| None),
        "setAllowPrerelease" => cm.set(&["settings", "launcher", "allowPrerelease"], a[0].clone()).map(|_| None),
        "setDataDirectory" => cm.set(&["settings", "launcher", "dataDirectory"], a[0].clone()).map(|_| None),
        "getCommonDirectory" => cm.get_common_directory().map(|v| Some(json!(v))),
        "getInstanceDirectory" => cm.get_instance_directory().map(|v| Some(json!(v))),
        "getClientToken" => cm.get(&["clientToken"], false),
        "setClientToken" => cm.set(&["clientToken"], a[0].clone()).map(|_| None),
        "getSelectedServer" => cm.get_selected_server(b(0)),
        "setSelectedServer" => cm.set(&["selectedServer"], a[0].clone()).map(|_| None),
        "getNewsCache" => cm.get(&["newsCache"], false),
        "setNewsCache" => cm.set(&["newsCache"], a[0].clone()).map(|_| None),
        "setNewsCacheDismissed" => cm.set(&["newsCache", "dismissed"], a[0].clone()).map(|_| None),
        "getAuthAccounts" => cm.get(&["authenticationDatabase"], false),
        "getAuthAccount" => cm.get_auth_account(s(&a[0])),
        "getSelectedAccount" => cm.get_selected_account(),
        "setSelectedAccount" => cm.set_selected_account(s(&a[0])),
        "addMicrosoftAuthAccount" => cm
            .add_microsoft_auth_account(s(&a[0]), a[1].clone(), s(&a[2]), a[3].clone(), a[4].clone(), a[5].clone(), a[6].clone())
            .map(Some),
        "updateMicrosoftAuthAccount" => cm
            .update_microsoft_auth_account(s(&a[0]), a[1].clone(), a[2].clone(), a[3].clone(), a[4].clone(), a[5].clone())
            .map(Some),
        "removeAuthAccount" => cm.remove_auth_account(s(&a[0])).map(|v| Some(json!(v))),
        "getModConfigurations" => cm.get(&["modConfigurations"], false),
        "setModConfigurations" => cm.set(&["modConfigurations"], a[0].clone()).map(|_| None),
        "getModConfiguration" => cm.get_mod_configuration(s(&a[0])).map(Some),
        "setModConfiguration" => cm.set_mod_configuration(s(&a[0]), a[1].clone()).map(|_| None),
        "ensureJavaConfig" => cm.ensure_java_config(s(&a[0]), &a[1], &a[2]).map(|_| None),
        "getMinRAM" => cm.get_java(s(&a[0]), "minRAM"),
        "getMaxRAM" => cm.get_java(s(&a[0]), "maxRAM"),
        "getJavaExecutable" => cm.get_java(s(&a[0]), "executable"),
        "getJVMOptions" => cm.get_java(s(&a[0]), "jvmOptions"),
        "setMinRAM" => cm.set_java(s(&a[0]), "minRAM", a[1].clone()).map(|_| None),
        "setMaxRAM" => cm.set_java(s(&a[0]), "maxRAM", a[1].clone()).map(|_| None),
        "setJavaExecutable" => cm.set_java(s(&a[0]), "executable", a[1].clone()).map(|_| None),
        "setJVMOptions" => cm.set_java(s(&a[0]), "jvmOptions", a[1].clone()).map(|_| None),
        "save" => cm.save().map(|_| None),
        "load" => Ok(None), // already loaded at startup
        "getAbsoluteMinRAM" => some(cm.get_absolute_min_ram(&a[0])),
        "getAbsoluteMaxRAM" => some(cm.get_absolute_max_ram()),
        "getTempNativeFolder" => some(json!(cm.get_temp_native_folder())),
        "isLoaded" => some(json!(cm.is_loaded())),
        "isFirstLaunch" => some(json!(cm.is_first_launch())),
        "getLauncherDirectory" => some(json!(cm.get_launcher_directory())),
        other => Err(format!("unknown config op {other}")),
    }
}


#[cfg(test)]
mod legacy_account_tests {
    use super::*;

    #[test]
    fn load_forgets_mojang_accounts_and_reselects() {
        let d = std::env::temp_dir().join(format!("rl-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let acc = |t: &str| json!({ "type": t, "accessToken": "x", "username": "u", "uuid": "i", "displayName": "u" });
        let cfg = json!({ "selectedAccount": "a", "authenticationDatabase": { "a": acc("mojang"), "b": acc("microsoft") } });
        fs::write(d.join("config.json"), cfg.to_string()).unwrap();
        let mut cm = ConfigManager::new(&d, &d, 8 << 30);
        cm.load().unwrap();
        assert!(cm.get_auth_account("a").unwrap().is_none());
        assert!(cm.get_auth_account("b").unwrap().is_some());
        assert_eq!(cm.get(&["selectedAccount"], false).unwrap(), Some(json!("b")));
        let _ = fs::remove_dir_all(&d);
    }
}
