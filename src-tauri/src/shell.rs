//! The Electron main-process shell: trash, update check, Discord rich presence.
//! Not testable without a live Discord / GitHub release: the sockets and the HTTP call.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

type R<T> = Result<T, String>;

// ---- auto update (`tauri-plugin-updater`, signed `latest.json` on the GitHub release) ----

/// What `check` found, kept for `download` then `install`.
#[derive(Default)]
pub struct Updater {
    found: Mutex<Option<tauri_plugin_updater::Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
    /// The user skipped this version: it is not installed on close (Install Now still works).
    skipped: std::sync::atomic::AtomicBool,
}

impl Updater {
    /// `{version, releaseName, releaseNotes (HTML)}` or null. ponytail: the endpoint is `releases/latest`, which has no
    /// prereleases, so "allow prerelease" does nothing; add a second endpoint if it is needed.
    pub fn check(&self, app: &tauri::AppHandle) -> R<Value> {
        use tauri_plugin_updater::UpdaterExt;
        let u = tauri::async_runtime::block_on(app.updater().map_err(|e| e.to_string())?.check()).map_err(|e| e.to_string())?;
        let info = u.as_ref().map_or(Value::Null, |u| json!({ "version": u.version, "releaseName": format!("v{}", u.version), "releaseNotes": crate::changelog::render(u.body.as_deref().unwrap_or("_No release notes._")) }));
        *self.found.lock().unwrap() = u;
        Ok(info)
    }

    /// Emits `updater-progress` `[received, total]` (total 0 when unknown) as the bytes arrive.
    pub fn download(&self, app: &tauri::AppHandle) -> R<()> {
        use tauri::Emitter;
        let u = self.found.lock().unwrap().clone().ok_or("no update checked")?;
        let mut got = 0u64;
        let b = tauri::async_runtime::block_on(u.download(
            |chunk, total| {
                got += chunk as u64;
                let _ = app.emit("updater-progress", json!([got, total.unwrap_or(0)]));
            },
            || {},
        ))
        .map_err(|e| e.to_string())?;
        *self.bytes.lock().unwrap() = Some(b);
        Ok(())
    }

    pub fn skip(&self) {
        self.skipped.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Downloaded and wanted: what the close handler installs.
    pub fn ready(&self) -> bool {
        self.bytes.lock().unwrap().is_some() && !self.skipped.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Installs the downloaded update, then restarts or exits (on Windows the installer ends the app itself).
    pub fn install(&self, app: &tauri::AppHandle, restart: bool) -> R<()> {
        let (u, b) = (self.found.lock().unwrap().clone(), self.bytes.lock().unwrap().take());
        let (u, b) = u.zip(b).ok_or("no downloaded update")?;
        u.install(b).map_err(|e| e.to_string())?;
        if restart {
            app.restart()
        }
        app.exit(0);
        Ok(())
    }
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
