//! `MojangRestAPI.status`, `getDefaultStatuses` and `statusToHex` from helios-core
//! (`mojang/rest/MojangRestAPI.js`). The Mojang (Yggdrasil) login is gone: accounts are Microsoft only.
use serde_json::{json, Value};
use std::time::Duration;

pub const STATUS_ENDPOINT: &str =
    "https://raw.githubusercontent.com/AventiumSoftworks/helios-status-page/master/history/summary.json";

pub fn default_statuses() -> Vec<Value> {
    [
        ("mojang-multiplayer-session-service", "Multiplayer Session Service", true),
        ("minecraft-skins", "Minecraft Skins", false),
        ("mojang-s-public-api", "Public API", false),
        ("mojang-accounts-website", "Mojang Accounts Website", false),
        ("microsoft-o-auth-server", "Microsoft OAuth Server", true),
        ("xbox-live-auth-server", "Xbox Live Auth Server", true),
        ("xbox-live-gatekeeper", "Xbox Live Gatekeeper", true),
        ("microsoft-minecraft-api", "Minecraft API for Microsoft Accounts", true),
        ("microsoft-minecraft-profile", "Minecraft Profile for Microsoft Accounts", false),
    ]
    .iter()
    .map(|(service, name, essential)| json!({ "service": service, "status": "grey", "name": name, "essential": essential }))
    .collect()
}

pub fn status_to_hex(status: &str) -> &'static str {
    match status.to_lowercase().as_str() {
        "green" => "#a5c325",
        "yellow" => "#eac918",
        "red" => "#c32625",
        _ => "#848484",
    }
}

/// `MojangRestAPI.status()` against `url`: `{ data, responseStatus }` (0 = success, 1 = error).
fn status(url: &str) -> Value {
    let mut statuses = default_statuses();
    let ok = try_status(&mut statuses, url).is_some();
    if !ok {
        for s in &mut statuses {
            s["status"] = json!("grey");
        }
    }
    json!({ "data": statuses, "responseStatus": if ok { 0 } else { 1 } })
}

/// `None` on any failure (transport, HTTP error, bad JSON, unexpected body).
fn try_status(statuses: &mut [Value], url: &str) -> Option<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get(url).call().ok()?;
    let text = resp.body_mut().read_to_string().ok()?;
    if text.is_empty() {
        return Some(());
    }
    let Value::Array(items) = serde_json::from_str(&text).ok()? else { return None };
    for item in &items {
        let Some(slug) = item.get("slug").and_then(Value::as_str) else { continue };
        if let Some(mine) = statuses.iter_mut().find(|m| m["service"] == slug) {
            mine["status"] = json!(if item.get("status").and_then(Value::as_str) == Some("up") { "green" } else { "red" });
        }
    }
    Some(())
}

pub fn call(op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    Ok(Some(match op {
        "status" => status(args.first().and_then(Value::as_str).unwrap_or(STATUS_ENDPOINT)),
        "getDefaultStatuses" => json!(default_statuses()),
        "statusToHex" => json!(status_to_hex(args.first().and_then(Value::as_str).unwrap_or_default())),
        other => return Err(format!("unknown mojang_rest op {other}")),
    }))
}
