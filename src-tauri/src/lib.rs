pub mod config;
pub mod dropin;
pub mod lang;
pub mod serverstatus;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

struct AppState {
    config: Mutex<config::ConfigManager>,
    lang: lang::Lang,
}

/// The renderer's `ConfigManager.<op>(...args)`. JS `undefined` comes back as `null`.
#[tauri::command]
fn config_call(state: tauri::State<AppState>, op: String, args: Vec<serde_json::Value>) -> Result<serde_json::Value, String> {
    let mut cm = state.config.lock().map_err(|e| e.to_string())?;
    let r = config::call(&mut cm, &op, &args)?;
    // Same as the JS renderer: every mutation is persisted by an explicit `save`.
    Ok(r.unwrap_or(serde_json::Value::Null))
}

#[tauri::command]
fn config_save(state: tauri::State<AppState>) -> Result<(), String> {
    state.config.lock().map_err(|e| e.to_string())?.save()
}

/// The whole config, so the renderer can answer its synchronous getters from memory.
#[tauri::command]
fn config_snapshot(state: tauri::State<AppState>) -> Result<serde_json::Value, String> {
    state.config.lock().map_err(|e| e.to_string())?.snapshot()
}

/// `LangLoader.query(id, placeholders)`; `undefined` comes back as `null`.
#[tauri::command]
fn lang_query(state: tauri::State<AppState>, id: String, placeholders: Option<HashMap<String, String>>) -> Result<Option<String>, String> {
    state.lang.query(&id, placeholders.as_ref()).map_err(|e| format!("{e:?}"))
}

#[tauri::command]
async fn get_server_status(address: String, port: Option<u16>) -> Result<serverstatus::Status, String> {
    tauri::async_runtime::spawn_blocking(move || serverstatus::get_status(&address, port))
        .await
        .map_err(|e| e.to_string())?
}

/// Electron's `userData` for this app was `<config dir>/RedLauncher`: keep it so existing
/// installs find their `config.json`.
fn launcher_dir(app: &tauri::AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    Ok(app.path().config_dir()?.join("RedLauncher"))
}

/// `APPDATA || $HOME` (macOS: `$HOME/Library/Application Support`), as in `configmanager.js`.
fn sys_root() -> PathBuf {
    if let Some(a) = std::env::var_os("APPDATA") {
        return a.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        home
    }
}

/// Synchronous RPC for the renderer shim (`app/assets/js/tauri-shim.js`): the launcher's renderer
/// code calls `ConfigManager`/`LangLoader` synchronously, which `invoke()` cannot do. The shim
/// POSTs JSON to `rlsync://localhost/<endpoint>` with a synchronous XHR; this answers it.
fn rlsync(app: &tauri::AppHandle, path: &str, body: &[u8]) -> serde_json::Value {
    use serde_json::{json, Value};
    let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let res: Result<Option<Value>, String> = (|| match path {
        "/config_call" => {
            let state = app.state::<AppState>();
            let mut cm = state.config.lock().map_err(|e| e.to_string())?;
            let args = req["args"].as_array().cloned().unwrap_or_default();
            config::call(&mut cm, req["op"].as_str().unwrap_or(""), &args)
        }
        "/lang_query" => {
            let ph: Option<HashMap<String, String>> = req["ph"].as_object().map(|m| {
                m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect()
            });
            let state = app.state::<AppState>();
            let r = state.lang.query(req["id"].as_str().unwrap_or(""), ph.as_ref()).map_err(|e| format!("{e:?}"))?;
            Ok(r.map(Value::String))
        }
        "/log" => {
            if cfg!(debug_assertions) {
                eprintln!("[webview] {}", req["msg"].as_str().unwrap_or_default());
            }
            Ok(None)
        }
        other => Err(format!("unknown endpoint {other}")),
    })();
    match res {
        Ok(Some(v)) => json!({ "v": v }),
        Ok(None) => json!({ "undef": true }),
        Err(e) => json!({ "err": e }),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_uri_scheme_protocol("rlsync", |ctx, request| {
            let out = if request.method() == tauri::http::Method::OPTIONS {
                Vec::new()
            } else {
                rlsync(ctx.app_handle(), request.uri().path(), request.body()).to_string().into_bytes()
            };
            tauri::http::Response::builder()
                .header("Access-Control-Allow-Origin", "*")
                .header("Access-Control-Allow-Headers", "*")
                .header("Content-Type", "application/json")
                .body(std::borrow::Cow::Owned(out))
                .expect("static response")
        })
        .setup(|app| {
            let mut sys = sysinfo::System::new();
            sys.refresh_memory();
            let mut cm = config::ConfigManager::new(&launcher_dir(app.handle())?, &sys_root(), sys.total_memory());
            cm.load()?;
            app.manage(AppState { config: Mutex::new(cm), lang: lang::Lang::setup().map_err(|e| format!("{e:?}"))? });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![config_call, config_save, config_snapshot, lang_query, get_server_status])
        .run(tauri::generate_context!())
        .expect("error while running RedLauncher");
}
