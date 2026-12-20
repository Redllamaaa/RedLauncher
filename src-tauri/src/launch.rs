//! The launch sequence of the former `dlAsync` (landing.js): validate and repair the instance,
//! fetch the manifests, build the command line and spawn the game. Progress goes to the page as
//! `launch` events; the page only draws it. Java discovery stays in the page: it asks the user.
use crate::{config, dl, processbuilder, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{Emitter, Manager};

/// Runs the sequence for `server_id`. `Ok({spawned})` once the game runs, `Ok({failure: {title,
/// desc}})` for the errors the page shows in its own dialog, `Err` for the rest (the page's generic
/// launch failure dialog).
pub fn run(app: &tauri::AppHandle, server_id: &str, platform: &str, arch: &str, js_dir: &str) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let t = |id: &str| state.lang.query_js(&format!("landing.dlAsync.{id}"), None).ok().flatten().unwrap_or_default();
    let emit = |kind: &str, v: Value| {
        let _ = app.emit("launch", json!({ "kind": kind, "value": v }));
    };
    let details = |id: &str| emit("details", json!(t(id)));
    let failure = |title: &str, desc: String| Ok(json!({ "failure": { "title": t(title), "desc": desc } }));
    let cfg = |op: &str, args: &[Value]| -> Result<Value, String> {
        let mut cm = state.config.lock().map_err(|e| e.to_string())?;
        Ok(config::call(&mut cm, op, args)?.unwrap_or(Value::Null))
    };
    let dl_call = |op: &str, a: &[Value], push: &(dyn Fn(Value) + Sync)| dl::api::call_with(&state.dl, op, a, platform, arch, push);
    let no_push = |_: Value| {};

    let (common, instance, launcher) = (cfg("getCommonDirectory", &[])?, cfg("getInstanceDirectory", &[])?, cfg("getLauncherDirectory", &[])?);
    let model = state.distro.lock().map_err(|e| e.to_string())?.model().cloned().ok_or("TypeError")?;
    let server = model["servers"].as_array().and_then(|a| a.iter().find(|s| s["rawServer"]["id"] == server_id)).cloned().ok_or("TypeError")?;
    let displayable = |r: &Value| r["error"]["displayable"].as_str().map(String::from).unwrap_or_else(|| t("seeConsoleForDetails"));

    details("validatingFileIntegrity");
    let invalid = AtomicU64::new(0);
    let r = dl_call("validate", &[common.clone(), instance.clone(), launcher, json!(server_id)], &|m| match m["response"].as_str() {
        Some("validateProgress") => emit("launch", m["percent"].clone()),
        Some("validateComplete") => invalid.store(m["invalidCount"].as_u64().unwrap_or(0), Ordering::SeqCst),
        _ => {}
    })?;
    if let Some(r) = r.filter(|r| r.get("error").is_some()) {
        return failure("errorDuringFileVerificationTitle", displayable(&r));
    }
    emit("launch", json!(100));

    if invalid.load(Ordering::SeqCst) > 0 {
        details("downloadingFiles");
        emit("launch", json!(0));
        let r = dl_call("download", &[], &|m| {
            if m["response"] == "downloadProgress" {
                emit("download", m["percent"].clone());
                emit("bytes", json!([m["received"], m["total"]]));
            }
        })?;
        if let Some(r) = r.filter(|r| r.get("error").is_some()) {
            return Ok(json!({ "failure": { "title": t("errorDuringFileDownloadTitle"), "desc": displayable(&r), "retry": true } }));
        }
    }
    emit("download", json!(100));
    dl_call("destroy", &[], &no_push)?;

    details("preparingToLaunch");
    let mc_version = server["rawServer"]["minecraftVersion"].clone();
    let mod_manifest = dl_call("loadModLoaderVersionJson", &[common.clone(), model.clone(), json!(server_id)], &no_push)?.unwrap_or(Value::Null);
    let vanilla = dl_call("getVersionJson", &[common.clone(), mc_version], &no_push)?.unwrap_or(Value::Null);

    let auth = cfg("getSelectedAccount", &[])?;
    if auth.is_null() {
        return Err("You must be logged into an account.".into());
    }
    details("launchingGame");
    let id = json!(server_id);
    let input = json!({
        "server": server, "vanillaManifest": vanilla, "modManifest": mod_manifest, "authUser": auth,
        "launcherVersion": app.package_info().version.to_string(),
        "cfg": {
            "instanceDir": instance, "commonDir": common,
            "modConfig": cfg("getModConfiguration", &[id.clone()])?["mods"],
            "maxRAM": cfg("getMaxRAM", &[id.clone()])?, "minRAM": cfg("getMinRAM", &[id.clone()])?, "jvmOptions": cfg("getJVMOptions", &[id.clone()])?,
            "fullscreen": cfg("getFullscreen", &[])?, "width": cfg("getGameWidth", &[])?, "height": cfg("getGameHeight", &[])?, "autoConnect": cfg("getAutoConnect", &[])?,
            "tempNativeFolder": cfg("getTempNativeFolder", &[])?, "javaExecutable": cfg("getJavaExecutable", &[id])?, "detached": cfg("getLaunchDetached", &[])?,
        },
    });
    match processbuilder::call(&state.pb, "build", &[input], platform, arch, js_dir) {
        Ok(spawned) => {
            details("doneEnjoyServer");
            Ok(json!({ "spawned": spawned }))
        }
        Err(e) => {
            crate::log(&format!("Error during launch: {e}"));
            failure("errorDuringLaunchTitle", t("checkConsoleForDetails"))
        }
    }
}
