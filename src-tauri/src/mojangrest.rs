//! `MojangRestAPI.status`, `getDefaultStatuses` and `statusToHex` from helios-core
//! (`mojang/rest/MojangRestAPI.js`), checked against the Node original in
//! `tests/mojangrest_golden.rs`; the auth calls (authenticate, validate, refresh, invalidate) and
//! `MojangResponse.js`'s error decoding are checked in `tests/msauth_golden.rs`.
use crate::authhttp::{send, Body, Failure};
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

pub const AUTH_ENDPOINT: &str = "https://authserver.mojang.com";

/// `MojangErrorCode` (`MojangResponse.js`): the numeric values the renderer compares against.
const ERROR_METHOD_NOT_ALLOWED: u8 = 0;
const ERROR_NOT_FOUND: u8 = 1;
const ERROR_USER_MIGRATED: u8 = 2;
const ERROR_INVALID_CREDENTIALS: u8 = 3;
const ERROR_RATELIMIT: u8 = 4;
const ERROR_INVALID_TOKEN: u8 = 5;
const ERROR_ACCESS_TOKEN_HAS_PROFILE: u8 = 6;
const ERROR_CREDENTIALS_MISSING: u8 = 7;
const ERROR_INVALID_SALT_VERSION: u8 = 8;
const ERROR_UNSUPPORTED_MEDIA_TYPE: u8 = 9;
const ERROR_GONE: u8 = 10;
const ERROR_UNREACHABLE: u8 = 11;
const UNKNOWN: u8 = 13;

pub fn decipher_error_code(body: &Value) -> u8 {
    let s = |k: &str| body.get(k).and_then(Value::as_str);
    match s("error") {
        Some("Method Not Allowed") => ERROR_METHOD_NOT_ALLOWED,
        Some("Not Found") => ERROR_NOT_FOUND,
        Some("Unsupported Media Type") => ERROR_UNSUPPORTED_MEDIA_TYPE,
        Some("ForbiddenOperationException") => {
            if s("cause") == Some("UserMigratedException") {
                return ERROR_USER_MIGRATED;
            }
            match s("errorMessage") {
                Some("Invalid credentials. Invalid username or password.") => ERROR_INVALID_CREDENTIALS,
                Some("Invalid credentials.") => ERROR_RATELIMIT,
                Some("Invalid token.") => ERROR_INVALID_TOKEN,
                Some("Forbidden") => ERROR_CREDENTIALS_MISSING,
                _ => UNKNOWN,
            }
        }
        Some("IllegalArgumentException") => match s("errorMessage") {
            Some("Access token already has a profile assigned.") => ERROR_ACCESS_TOKEN_HAS_PROFILE,
            Some("Invalid salt version") => ERROR_INVALID_SALT_VERSION,
            _ => UNKNOWN,
        },
        Some("ResourceException") | Some("GoneException") => ERROR_GONE,
        _ => UNKNOWN,
    }
}

/// Problems with the code rather than the data.
pub fn is_internal_error(code: u8) -> bool {
    matches!(code, ERROR_METHOD_NOT_ALLOWED | ERROR_NOT_FOUND | ERROR_ACCESS_TOKEN_HAS_PROFILE | ERROR_CREDENTIALS_MISSING | ERROR_INVALID_SALT_VERSION | ERROR_UNSUPPORTED_MEDIA_TYPE)
}

/// `MojangRestAPI.handleGotError`; `data` is the original's `dataProvider()` (None = undefined).
fn auth_error(op: &str, f: &Failure, data: Option<Value>) -> Value {
    eprintln!("[Mojang] Error during {op} request: {}", f.message());
    let code = match f {
        Failure::Http { body, .. } => decipher_error_code(body),
        Failure::Transport { not_found: true, .. } => ERROR_UNREACHABLE,
        _ => UNKNOWN,
    };
    let mut r = json!({ "responseStatus": 1, "error": f.message(), "mojangErrorCode": code, "isInternalError": is_internal_error(code) });
    if let Some(d) = data {
        r["data"] = d;
    }
    r
}

fn post(base: &str, path: &str, body: &Value) -> Result<(u16, Value), Failure> {
    send("POST", &format!("{}/{path}", base.trim_end_matches('/')), &[], Body::Json(body))
}

fn flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

/// `authenticate`, `validate`, `refresh` and `invalidate` against the auth server at `base`.
/// `null` arguments mean "not given": the IPC cannot tell `undefined` from `null`.
pub fn auth_call(base: &str, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
    let ok = |data: Value| json!({ "data": data, "responseStatus": 0 });
    Ok(Some(match op {
        "authenticate" => {
            let agent = if a(4).is_null() { json!({ "name": "Minecraft", "version": 1 }) } else { a(4) };
            let mut body = json!({ "agent": agent, "username": a(0), "password": a(1), "requestUser": flag(args.get(3), true) });
            if !a(2).is_null() {
                body["clientToken"] = a(2);
            }
            match post(base, "authenticate", &body) {
                Ok((_, data)) => ok(data),
                Err(f) => auth_error("Mojang Authenticate", &f, Some(Value::Null)),
            }
        }
        "validate" => match post(base, "validate", &json!({ "accessToken": a(0), "clientToken": a(1) })) {
            Ok((status, _)) => ok(json!(status == 204)),
            Err(Failure::Http { status: 403, .. }) => ok(json!(false)),
            Err(f) => auth_error("Mojang Validate", &f, Some(json!(false))),
        },
        "invalidate" => match post(base, "invalidate", &json!({ "accessToken": a(0), "clientToken": a(1) })) {
            Ok(_) => json!({ "responseStatus": 0 }),
            Err(f) => auth_error("Mojang Invalidate", &f, None),
        },
        "refresh" => match post(base, "refresh", &json!({ "accessToken": a(0), "clientToken": a(1), "requestUser": flag(args.get(2), true) })) {
            Ok((_, data)) => ok(data),
            Err(f) => auth_error("Mojang Refresh", &f, Some(Value::Null)),
        },
        other => return Err(format!("unknown mojang auth op {other}")),
    }))
}
