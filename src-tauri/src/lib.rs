pub mod authmanager;
mod changelog;
mod launch;
mod settingsmods;
pub mod config;
pub mod authhttp;
pub mod dl;
pub mod distribution;
pub mod distroapi;
pub mod dropin;
pub mod lang;
pub mod java;
pub mod maven;
pub mod processbuilder;
pub mod microsoft;
pub mod mojangrest;
pub mod msftwindow;
pub mod mojangutils;
pub mod semverutil;
pub mod shell;
pub mod serverstatus;
pub mod statusping;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager};

struct AppState {
    config: Mutex<config::ConfigManager>,
    distro: Mutex<distroapi::DistributionApi>,
    mojang: Mutex<mojangrest::MojangRest>,
    lang: lang::Lang,
    dl: dl::api::State,
    pb: processbuilder::State,
    discord: shell::Discord,
    updater: shell::Updater,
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

/// Synchronous RPC for the renderer shim (`app/assets/js/rl.js`): the launcher's renderer
/// code calls `ConfigManager`, `LangLoader`, window and shell functions synchronously, which
/// `invoke()` cannot do. The shim POSTs JSON to `rlsync://localhost/<endpoint>` with a
/// synchronous XHR; this answers it. It runs on its own thread (window calls need the main thread,
/// which is busy serving this very request).
fn rlsync(app: &tauri::AppHandle, path: &str, body: &[u8]) -> serde_json::Value {
    use serde_json::{json, Value};
    let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let args = req["args"].as_array().cloned().unwrap_or_default();
    let op = req["op"].as_str().unwrap_or("");
    let res: Result<Option<Value>, String> = (|| match path {
        "/config_call" => {
            let state = app.state::<AppState>();
            let mut cm = state.config.lock().map_err(|e| e.to_string())?;
            config::call(&mut cm, op, &args)
        }
        "/lang_query" => {
            let ph: Option<HashMap<String, String>> = req["ph"].as_object().map(|m| {
                m.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), String::from))).collect()
            });
            let state = app.state::<AppState>();
            let r = state.lang.query(req["id"].as_str().unwrap_or(""), ph.as_ref()).map_err(|e| format!("{e:?}"))?;
            Ok(r.map(Value::String))
        }
        "/dropin_call" => dropin::call(op, &args),
        // Network and disk: the renderer calls this with an async `fetch`, not the sync XHR.
        "/distro_api" => {
            let p = req["params"].clone();
            let sv = |k: &str| p[k].as_str().unwrap_or_default().to_string();
            let params = distroapi::Params {
                launcher_dir: sv("launcherDirectory"),
                common_dir: sv("commonDir"),
                instance_dir: sv("instanceDir"),
                remote_url: sv("remoteUrl"),
                dev_mode: p["devMode"].as_bool().unwrap_or(false),
                platform: node_platform().into(),
                arch: node_arch().into(),
            };
            let state = app.state::<AppState>();
            let mut api = state.distro.lock().map_err(|e| e.to_string())?;
            match op {
                "getDistribution" => api.get_distribution(&params),
                "getDistributionLocalLoadOnly" => api.get_distribution_local_load_only(&params),
                "refreshDistributionOrFallback" => api.refresh_distribution_or_fallback(&params),
                other => Err(format!("unknown distro_api op {other}")),
            }
        }
        "/semver" => match op {
            "prerelease" => Ok(Some(semverutil::prerelease(args.first().and_then(Value::as_str).unwrap_or_default()))),
            "satisfies" => {
                let a = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
                Ok(Some(json!(semverutil::satisfies(a(0), a(1)))))
            }
            other => Err(format!("unknown semver op {other}")),
        },
        "/os" => {
            let mut sys = sysinfo::System::new();
            sys.refresh_memory();
            match op {
                "totalmem" => Ok(Some(json!(sys.total_memory()))),
                "freemem" => Ok(Some(json!(sys.available_memory()))),
                "tmpdir" => Ok(Some(json!(std::env::temp_dir().to_string_lossy()))),
                "homedir" => Ok(Some(json!(std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default()))),
                "platform" => Ok(Some(json!(node_platform()))),
                "arch" => Ok(Some(json!(node_arch()))),
                other => Err(format!("unknown os op {other}")),
            }
        }
        // Runs `java` and does network and disk work: the renderer calls this with an async `fetch`.
        "/java_call" => java::call(&java::Env { platform: node_platform().into(), arch: node_arch().into() }, op, &args),
        // `status` hits the network, so the renderer calls it with an async `fetch`; the rest are pure.
        "/mojang_rest" => match op {
            "status" => {
                let state = app.state::<AppState>();
                let mut api = state.mojang.lock().map_err(|e| e.to_string())?;
                mojangrest::call(&mut api, op, &args)
            }
            _ => mojangrest::call(&mut mojangrest::MojangRest::default(), op, &args),
        },
        // Network (never holds the config lock across a request): async `fetch`.
        "/authmanager" => {
            let state = app.state::<AppState>();
            let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
            let env = authmanager::Env { cfg: &state.config, lang: &state.lang, ms: &microsoft::Endpoints::default(), client_id: req["clientId"].as_str().unwrap_or_default(), now: &now };
            authmanager::call(&env, op, &args)
        }
        // Blocks until the login/logout window is done: async `fetch`.
        "/msft_window" => {
            let title = app.state::<AppState>().lang.query(&format!("js.index.microsoft{}Title", if op == "login" { "Login" } else { "Logout" }), None).ok().flatten().unwrap_or_default();
            msftwindow::call(app, &title, op, &args)
        }
        // Opens a socket to the game server: called with an async `fetch`.
        "/server_status" => statusping::call(op, &args),
        // GitHub releases as change logs: network, so an async `fetch`.
        // The whole launch sequence: blocks until the game runs (async `fetch`), progress goes out as `launch` events.
        "/launch" => {
            let js_dir = app.path().resource_dir().map(|d| d.join("app/assets/js")).unwrap_or_default();
            let sid = args.first().and_then(Value::as_str).unwrap_or_default();
            launch::run(app, sid, node_platform(), node_arch(), &js_dir.to_string_lossy()).map(Some)
        }
        "/mods_call" => {
            let state = app.state::<AppState>();
            let sid = args.first().and_then(Value::as_str).unwrap_or_default().to_string();
            match op {
                "view" => {
                    let conf = state.config.lock().map_err(|e| e.to_string())?.get_mod_configuration(&sid)?;
                    let api = state.distro.lock().map_err(|e| e.to_string())?;
                    let model = api.model().ok_or("TypeError")?;
                    settingsmods::view(model, &sid, &conf).map(|v| Some(Value::Array(v)))
                }
                "save" => {
                    let mut cm = state.config.lock().map_err(|e| e.to_string())?;
                    let mut conf = cm.get_mod_configuration(&sid)?;
                    if let (Some(mods), Some(t)) = (conf.get_mut("mods"), args.get(1).and_then(Value::as_object)) {
                        settingsmods::apply(mods, t);
                    }
                    cm.set_mod_configuration(&sid, conf).map(|_| None)
                }
                other => Err(format!("unknown mods op {other}")),
            }
        }
        "/changelog" => changelog::fetch().map(|v| Some(Value::Array(v))),
        "/pack_changelog" => changelog::fetch_pack().map(|v| Some(Value::Array(v))),
        // Network and disk, blocks until done: async `fetch` (progress goes out as `dl-progress` events meanwhile).
        "/dl_call" => {
            if op == "downloadFile" {
                let url = args.first().and_then(Value::as_str).unwrap_or_default();
                let path = std::path::Path::new(args.get(1).and_then(Value::as_str).unwrap_or_default());
                let data = app.state::<AppState>().config.lock().map_err(|e| e.to_string())?.get_data_directory(false)?;
                let inside = data.as_ref().and_then(Value::as_str).is_some_and(|d| {
                    path.starts_with(d) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
                });
                if !url.starts_with("https://") || !inside {
                    return Err("downloadFile: refused".into());
                }
            }
            dl::api::call_with(&app.state::<AppState>().dl, op, &args, node_platform(), node_arch(), &|m| {
                let _ = app.emit("dl-progress", m);
            })
        }
        // Spawns the game (and extracts natives): blocks briefly, so a plain sync call. the renderer drains the output when it gets a `game-output` event.
        "/processbuilder" => {
            let js_dir = app.path().resource_dir().map(|d| d.join("app/assets/js")).unwrap_or_default();
            processbuilder::call(&app.state::<AppState>().pb, op, &args, node_platform(), node_arch(), &js_dir.to_string_lossy())
        }
        // Runs java until the jar is patched: async `fetch`.
        "/maven_call" => maven::call(op, &args),
        "/distro_call" => match op {
            "build" => {
                let s = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default().to_string();
                distribution::build(args.first().cloned().unwrap_or(Value::Null), &s(1), &s(2), node_platform(), node_arch()).map(Some)
            }
            other => Err(format!("unknown distro op {other}")),
        },
        "/path" => {
            let parts: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
            Ok(Some(json!(config::path_join_all(&parts))))
        }
        "/window" => window_call(app, op, &args),
        // The native open dialog (Electron's `dialog.showOpenDialog`); blocks until closed, fine on this thread.
        "/dialog" => {
            let o = args.first().cloned().unwrap_or_default();
            let mut d = rfd::FileDialog::new();
            if let Some(t) = o["title"].as_str() { d = d.set_title(t); }
            for f in o["filters"].as_array().into_iter().flatten() {
                let exts: Vec<&str> = f["extensions"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|e| *e != "*").collect();
                if !exts.is_empty() { d = d.add_filter(f["name"].as_str().unwrap_or_default(), &exts); }
            }
            let dir = o["properties"].as_array().into_iter().flatten().any(|p| p == "openDirectory");
            let picked = if dir { d.pick_folder() } else { d.pick_file() };
            Ok(Some(json!({ "canceled": picked.is_none(), "filePaths": picked.map(|p| vec![p.to_string_lossy().into_owned()]).unwrap_or_default() })))
        }
        "/discord" => {
            let d = &app.state::<AppState>().discord;
            match op {
                "init" => {
                    let a = args.first().cloned().unwrap_or_default();
                    let lang = &app.state::<AppState>().lang;
                    let q = |id: &str, ph: Option<&HashMap<String, String>>| lang.query_js(id, ph).ok().flatten().unwrap_or_default();
                    let short_id: HashMap<String, String> = [("shortId".to_string(), a["serv"]["shortId"].as_str().unwrap_or_default().to_string())].into();
                    let activity = json!({
                        "details": a["details"].as_str().map(str::to_string).unwrap_or_else(|| q("discord.waiting", None)),
                        "state": q("discord.state", Some(&short_id)),
                        "largeImageKey": a["serv"]["largeImageKey"],
                        "largeImageText": a["serv"]["largeImageText"],
                        "smallImageKey": a["gen"]["smallImageKey"],
                        "smallImageText": a["gen"]["smallImageText"],
                        "startTimestamp": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64),
                        "instance": false,
                    });
                    d.init(activity, a["gen"]["clientId"].as_str().unwrap_or_default().to_string());
                }
                "updateDetails" => d.update_details(args.first().cloned().unwrap_or_default()),
                "shutdown" => d.shutdown(),
                other => return Err(format!("unknown discord op {other}")),
            }
            Ok(None)
        }
        // Network: async `fetch`. `check` -> `{version, releaseNotes}` or null, then `download`, then `install` (restarts).
        "/updater" => {
            let u = &app.state::<AppState>().updater;
            match op {
                "check" => u.check(app).map(Some),
                "download" => u.download().map(|_| None),
                "install" => u.install(app).map(|_| None),
                other => Err(format!("unknown updater op {other}")),
            }
        }
        "/shell" => {
            let target = args.first().and_then(Value::as_str).ok_or("TypeError")?;
            // Only web links and existing folders: opening an arbitrary path or scheme can run a program.
            let ok = match op {
                "openExternal" => target.starts_with("https://") || target.starts_with("http://"),
                "openPath" => std::path::Path::new(target).is_dir(),
                _ => false,
            };
            if !ok {
                return Err(format!("shell {op}: refused"));
            }
            // Electron: openPath resolves to "" on success or an error message.
            Ok(Some(json!(open::that_detached(target).err().map(|e| e.to_string()).unwrap_or_default())))
        }
        "/app" => match op {
            "getVersion" => Ok(Some(json!(app.package_info().version.to_string()))),
            "isDev" => Ok(Some(json!(cfg!(debug_assertions)))),
            "platform" => Ok(Some(json!(node_platform()))),
            "arch" => Ok(Some(json!(node_arch()))),
            other => Err(format!("unknown app op {other}")),
        },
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

/// `process.platform` in Node's naming.
fn node_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

/// `process.arch` in Node's naming.
fn node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// `remote.getCurrentWindow().<op>(...)`.
fn window_call(app: &tauri::AppHandle, op: &str, args: &[serde_json::Value]) -> Result<Option<serde_json::Value>, String> {
    use serde_json::json;
    use tauri::window::{ProgressBarState, ProgressBarStatus};
    let win = app.get_webview_window("main").ok_or("no main window")?;
    let e = |e: tauri::Error| e.to_string();
    match op {
        "close" => win.close().map_err(e).map(|_| None),
        "minimize" => win.minimize().map_err(e).map(|_| None),
        "maximize" => win.maximize().map_err(e).map(|_| None),
        "unmaximize" => win.unmaximize().map_err(e).map(|_| None),
        "isMaximized" => win.is_maximized().map_err(e).map(|v| Some(json!(v))),
        "setProgressBar" => {
            // Electron: 0..1 is progress, 2 is indeterminate, -1 (or anything < 0) removes it.
            let p = args.first().and_then(serde_json::Value::as_f64).unwrap_or(-1.0);
            let state = if p < 0.0 {
                ProgressBarState { status: Some(ProgressBarStatus::None), progress: None }
            } else if p > 1.0 {
                ProgressBarState { status: Some(ProgressBarStatus::Indeterminate), progress: None }
            } else {
                ProgressBarState { status: Some(ProgressBarStatus::Normal), progress: Some((p * 100.0).round() as u64) }
            };
            win.set_progress_bar(state).map_err(e).map(|_| None)
        }
        #[cfg(debug_assertions)]
        "toggleDevTools" => {
            if win.is_devtools_open() { win.close_devtools() } else { win.open_devtools() }
            Ok(None)
        }
        #[cfg(not(debug_assertions))]
        "toggleDevTools" => Ok(None),
        other => Err(format!("unknown window op {other}")),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("rlsync", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            // Only the launcher's own page may use this: the Microsoft login window shows remote content.
            let allowed = ctx.webview_label() == "main";
            std::thread::spawn(move || {
                let out = if !allowed {
                    serde_json::json!({ "err": "forbidden" }).to_string().into_bytes()
                } else if request.method() == tauri::http::Method::OPTIONS {
                    Vec::new()
                } else {
                    rlsync(&app, request.uri().path(), request.body()).to_string().into_bytes()
                };
                responder.respond(
                    tauri::http::Response::builder()
                        .header("Access-Control-Allow-Origin", "*")
                        .header("Access-Control-Allow-Headers", "*")
                        .header("Content-Type", "application/json")
                        .body(std::borrow::Cow::Owned(out))
                        .expect("static response"),
                );
            });
        })
        .setup(|app| {
            let mut sys = sysinfo::System::new();
            sys.refresh_memory();
            let mut cm = config::ConfigManager::new(&launcher_dir(app.handle())?, &sys_root(), sys.total_memory());
            cm.load()?;
            // What preloader.js did: clear the natives folder in case a previous launch ended unexpectedly.
            let _ = std::fs::remove_dir_all(std::env::temp_dir().join(cm.get_temp_native_folder()));
            app.manage(AppState { config: Mutex::new(cm), distro: Mutex::new(distroapi::DistributionApi::default()), mojang: Mutex::new(mojangrest::MojangRest::default()), lang: lang::Lang::setup().map_err(|e| format!("{e:?}"))?, dl: Default::default(), pb: Default::default(), discord: Default::default(), updater: Default::default() });
            let _ = app.state::<AppState>().pb.app.set(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![config_call, config_save, config_snapshot, lang_query, get_server_status])
        .run(tauri::generate_context!())
        .expect("error while running RedLauncher");
}
