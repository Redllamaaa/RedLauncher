//! `MojangRestAPI.status`, `getDefaultStatuses` and `statusToHex` from helios-core
//! (`mojang/rest/MojangRestAPI.js`). The Mojang (Yggdrasil) login is gone: accounts are Microsoft only.
use serde_json::{ json, Value };
use std::time::Duration;

pub const STATUS_ENDPOINT: &str =
    "https://raw.githubusercontent.com/AventiumSoftworks/helios-status-page/master/history/summary.json";

const ESSENTIAL_ENDPOINT: &str = "https://status.essential.gg/v3/components.json";

pub fn default_statuses() -> Vec<Value> {
    [
        ("mojang-multiplayer-session-service", "Multiplayer Session Service", true),
        ("microsoft-o-auth-server", "Microsoft OAuth Server", true),
        ("xbox-live-auth-server", "Xbox Live Auth Server", true),
        ("xbox-live-gatekeeper", "Xbox Live Gatekeeper", true),
        ("microsoft-minecraft-api", "Minecraft API for Microsoft Accounts", true),
        ("essential:Connection Manager", "Essential Connection Manager", false),
        ("essential:Authentication", "Essential Authentication", false),
    ]
        .iter()
        .map(
            |(service, name, essential)|
                json!({ "service": service, "status": "grey", "name": name, "essential": essential })
        )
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
    // Each source only updates its own services; a failed one leaves them grey.
    let ok_mojang = try_status(&mut statuses, url).is_some();
    let ok_essential = try_essential(&mut statuses).is_some();
    let ok = ok_mojang || ok_essential;
    json!({ "data": statuses, "responseStatus": if ok { 0 } else { 1 } })
}

/// `None` on any failure (transport, HTTP error, bad JSON, unexpected body).
fn try_status(statuses: &mut [Value], url: &str) -> Option<()> {
    let agent: ureq::Agent = ureq::Agent
        ::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut resp = agent.get(url).call().ok()?;
    let text = resp.body_mut().read_to_string().ok()?;
    if text.is_empty() {
        return Some(());
    }
    let Value::Array(items) = serde_json::from_str(&text).ok()? else {
        return None;
    };
    for item in &items {
        let Some(slug) = item.get("slug").and_then(Value::as_str) else {
            continue;
        };
        if let Some(mine) = statuses.iter_mut().find(|m| m["service"] == slug) {
            mine["status"] = json!(
                if item.get("status").and_then(Value::as_str) == Some("up") {
                    "green"
                } else {
                    "red"
                }
            );
        }
    }
    Some(())
}

/// Instatus `components.json` (components may be nested in groups). `None` on any failure.
fn try_essential(statuses: &mut [Value]) -> Option<()> {
    let agent: ureq::Agent = ureq::Agent
        ::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let text = agent.get(ESSENTIAL_ENDPOINT).call().ok()?.body_mut().read_to_string().ok()?;
    let body: Value = serde_json::from_str(&text).ok()?;
    let mut stack: Vec<&Value> = body.get("components")?.as_array()?.iter().collect();
    while let Some(c) = stack.pop() {
        if let Some(children) = c.get("children").and_then(Value::as_array) {
            stack.extend(children);
        }
        let key = format!(
            "essential:{}",
            c.get("name").and_then(Value::as_str).unwrap_or_default()
        );
        if let Some(mine) = statuses.iter_mut().find(|m| m["service"] == key) {
            mine["status"] = json!(match c.get("status").and_then(Value::as_str) {
                Some("OPERATIONAL") => "green",
                Some("MAJOROUTAGE") => "red",
                _ => "yellow",
            });
        }
    }
    Some(())
}

pub fn call(op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    Ok(
        Some(match op {
            "status" => status(args.first().and_then(Value::as_str).unwrap_or(STATUS_ENDPOINT)),
            "getDefaultStatuses" => json!(default_statuses()),
            "statusToHex" =>
                json!(status_to_hex(args.first().and_then(Value::as_str).unwrap_or_default())),
            other => {
                return Err(format!("unknown mojang_rest op {other}"));
            }
        })
    )
}
