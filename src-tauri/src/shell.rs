//! The Electron main-process shell: trash, update check, Discord rich presence.
//! Golden-tested against Node: version ordering (`semver.gt`, `tests/shell_golden.rs`).
//! Not testable without a live Discord / GitHub release: the sockets and the HTTP call.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

type R<T> = Result<T, String>;

// ---- trash (`shell.trashItem`) ----

/// `{result, error}` like the main process handler returned.
pub fn trash_item(path: &str) -> Value {
    match trash::delete(path) {
        Ok(()) => json!({ "result": true }),
        Err(e) => json!({ "result": false, "error": e.to_string() }),
    }
}

// ---- update check (`electron-updater`, GitHub provider) ----

pub const RELEASES_URL: &str = "https://api.github.com/repos/Redllamaaa/RedLauncherOLD/releases";

/// electron-updater's rule: newest non-draft release (prereleases only when allowed) that is
/// strictly newer than `current`. Returns `{version, url}`. ponytail: no download/install, the
/// renderer opens `url`; real in-place updates need `tauri-plugin-updater` + a signing key.
pub fn pick_update(releases: &Value, current: &str, allow_pre: bool) -> Option<Value> {
    let cur = semver::Version::parse(current).ok()?;
    releases
        .as_array()?
        .iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false) && (allow_pre || !r["prerelease"].as_bool().unwrap_or(false)))
        .filter_map(|r| Some((semver::Version::parse(r["tag_name"].as_str()?.trim_start_matches('v')).ok()?, r)))
        .filter(|(v, _)| *v > cur)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(v, r)| json!({ "version": v.to_string(), "url": r["html_url"] }))
}

pub fn check_update(current: &str, allow_pre: bool) -> R<Option<Value>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build().into();
    let body: Value = agent.get(RELEASES_URL).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?.body_mut().read_json().map_err(|e| e.to_string())?;
    Ok(pick_update(&body, current, allow_pre))
}

// ---- Discord rich presence (`discordwrapper.js` + discord-rpc over IPC) ----

trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

fn connect() -> std::io::Result<Box<dyn Conn>> {
    let mut last = std::io::Error::from(std::io::ErrorKind::NotFound);
    for i in 0..10 {
        #[cfg(unix)]
        for dir in ["", "app/com.discordapp.Discord/", "snap.discord/"] {
            let base = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or("/tmp".into());
            match std::os::unix::net::UnixStream::connect(format!("{base}/{dir}discord-ipc-{i}")) {
                Ok(s) => return Ok(Box::new(s)),
                Err(e) => last = e,
            }
        }
        #[cfg(windows)]
        match std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\?\pipe\discord-ipc-{i}")) {
            Ok(s) => return Ok(Box::new(s)),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn frame(op: u32, payload: &Value) -> Vec<u8> {
    let b = payload.to_string().into_bytes();
    [&op.to_le_bytes()[..], &(b.len() as u32).to_le_bytes(), &b].concat()
}

fn read_frame(c: &mut dyn Conn) -> std::io::Result<Value> {
    let mut h = [0u8; 8];
    c.read_exact(&mut h)?;
    let mut b = vec![0u8; u32::from_le_bytes(h[4..].try_into().unwrap()) as usize];
    c.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// `SET_ACTIVITY` args as discord-rpc's `setActivity` builds them from the wrapper's activity
/// (undefined keys vanish in JSON, so nulls and absent groups are dropped).
pub fn set_activity_args(a: &Value, pid: u32) -> Value {
    let g = |k: &str| a.get(k).filter(|v| !v.is_null()).cloned();
    let truthy = |k: &str| g(k).is_some_and(|v| v.as_str() != Some(""));
    let mut act = serde_json::Map::new();
    for (k, v) in [("state", g("state")), ("details", g("details"))] {
        if let Some(v) = v { act.insert(k.into(), v); }
    }
    if let Some(s) = g("startTimestamp") { act.insert("timestamps".into(), json!({ "start": s })); }
    if ["largeImageKey", "largeImageText", "smallImageKey", "smallImageText"].iter().any(|k| truthy(k)) {
        let mut assets = serde_json::Map::new();
        for (k, js) in [("large_image", "largeImageKey"), ("large_text", "largeImageText"), ("small_image", "smallImageKey"), ("small_text", "smallImageText")] {
            if let Some(v) = g(js) { assets.insert(k.into(), v); }
        }
        act.insert("assets".into(), Value::Object(assets));
    }
    act.insert("instance".into(), json!(a["instance"].as_bool().unwrap_or(false)));
    json!({ "pid": pid, "activity": act })
}

#[derive(Default)]
pub struct Discord {
    activity: Arc<Mutex<Option<Value>>>,
    conn: Arc<Mutex<Option<Box<dyn Conn>>>>,
}

impl Discord {
    fn push(&self) {
        let (act, mut conn) = (self.activity.lock().unwrap(), self.conn.lock().unwrap());
        if let (Some(a), Some(c)) = (act.as_ref(), conn.as_mut()) {
            let msg = json!({ "cmd": "SET_ACTIVITY", "args": set_activity_args(a, std::process::id()), "nonce": "1" });
            // ponytail: replies are never read; a dead socket just stops updating.
            let _ = c.write_all(&frame(1, &msg));
        }
    }

    /// Returns at once; connecting happens on a thread (Discord may not be running).
    pub fn init(&self, activity: Value, client_id: String) {
        *self.activity.lock().unwrap() = Some(activity);
        let (act, conn) = (self.activity.clone(), self.conn.clone());
        let this = Discord { activity: act, conn };
        std::thread::spawn(move || {
            let Ok(mut c) = connect() else { return }; // no client running: nothing to do
            let hello = frame(0, &json!({ "v": 1, "client_id": client_id }));
            if c.write_all(&hello).is_err() || read_frame(c.as_mut()).is_err() {
                return;
            }
            *this.conn.lock().unwrap() = Some(c);
            this.push();
        });
    }

    pub fn update_details(&self, details: Value) {
        if let Some(a) = self.activity.lock().unwrap().as_mut() { a["details"] = details; }
        self.push();
    }

    pub fn shutdown(&self) {
        *self.activity.lock().unwrap() = None;
        if let Some(mut c) = self.conn.lock().unwrap().take() {
            let msg = json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id() }, "nonce": "2" });
            let _ = c.write_all(&frame(1, &msg));
        }
    }
}
