//! `MojangRestAPI.status`, `getDefaultStatuses` and `statusToHex` from helios-core
//! (`mojang/rest/MojangRestAPI.js`), checked against the Node original in
//! `tests/mojangrest_golden.rs`. The Mojang (Yggdrasil) login is gone: accounts are Microsoft only.
use serde_json::{json, Value};
use std::time::Duration;

pub const STATUS_ENDPOINT: &str =
    "https://raw.githubusercontent.com/AventiumSoftworks/helios-status-page/master/history/summary.json";

/// The static `MojangRestAPI.statuses` list: mutated by every `status()` call, as in the original.
pub struct MojangRest {
    statuses: Vec<Value>,
}

impl Default for MojangRest {
    fn default() -> Self {
        Self { statuses: default_statuses() }
    }
}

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

impl MojangRest {
    /// `MojangRestAPI.status()` against `url`: `{ data, responseStatus }` (0 = success, 1 = error).
    pub fn status(&mut self, url: &str) -> Value {
        let ok = self.try_status(url).is_some();
        if !ok {
            for s in &mut self.statuses {
                s["status"] = json!("grey");
            }
        }
        json!({ "data": self.statuses, "responseStatus": if ok { 0 } else { 1 } })
    }

    /// `None` is any failure the original's catch block handles (transport, HTTP error, bad JSON,
    /// or a body the `for...of` cannot walk). Entries before a failing one stay applied.
    fn try_status(&mut self, url: &str) -> Option<()> {
        // `got` had no timeout here, so a stalled server hung the request; 30 s instead.
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
        let mut resp = agent.get(url).call().ok()?;
        let text = resp.body_mut().read_to_string().ok()?;
        // got 11: an empty body is the empty string, which iterates zero times.
        let body: Value = if text.is_empty() { json!("") } else { serde_json::from_str(&text).ok()? };
        match body {
            Value::Array(items) => {
                for item in &items {
                    // `status.slug` on null throws; on other primitives it is undefined.
                    if item.is_null() {
                        return None;
                    }
                    let Some(slug) = item.get("slug").and_then(Value::as_str) else { continue };
                    if let Some(mine) = self.statuses.iter_mut().find(|m| m["service"] == slug) {
                        mine["status"] = json!(if item.get("status").and_then(Value::as_str) == Some("up") { "green" } else { "red" });
                    }
                }
                Some(())
            }
            // A string iterates its characters, none of which has a `slug`.
            Value::String(_) => Some(()),
            _ => None,
        }
    }
}

pub fn call(api: &mut MojangRest, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    Ok(Some(match op {
        "status" => api.status(args.first().and_then(Value::as_str).unwrap_or(STATUS_ENDPOINT)),
        "getDefaultStatuses" => json!(default_statuses()),
        "statusToHex" => match args.first() {
            Some(Value::String(s)) => json!(status_to_hex(s)),
            _ => return Err("TypeError: status.toLowerCase is not a function".into()),
        },
        other => return Err(format!("unknown mojang_rest op {other}")),
    }))
}
