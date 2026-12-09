//! helios-core `microsoft/rest/MicrosoftAuth.js` and `MicrosoftResponse.js`.
//! Every call returns `{ data, responseStatus, error?,
//! microsoftErrorCode? }` (0 = success, 1 = error); `error` is a message string, not a got error.
use crate::authhttp::{js_str, send, Body, Failure};
use serde_json::{json, Value};
use std::time::Duration;

pub struct Endpoints {
    pub token: String,
    pub xbl: String,
    pub xsts: String,
    pub mc_auth: String,
    pub mc_profile: String,
    /// Delay before the first retry of the profile GET (got: 1 s, doubling). Tests shrink it.
    pub retry_base_ms: u64,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            token: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token".into(),
            xbl: "https://user.auth.xboxlive.com/user/authenticate".into(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".into(),
            mc_auth: "https://api.minecraftservices.com/authentication/login_with_xbox".into(),
            mc_profile: "https://api.minecraftservices.com/minecraft/profile".into(),
            retry_base_ms: 1000,
        }
    }
}

const UNKNOWN: u64 = 0;
const NO_PROFILE: u64 = 1;
/// No response at all (offline, DNS, refused): not an answer about the account.
pub const NETWORK: u64 = 3;

/// `decipherErrorCode`: only a numeric `XErr` of the three known values counts.
fn decipher(body: &Value) -> u64 {
    match body.get("XErr").and_then(Value::as_u64) {
        Some(n @ (2148916233 | 2148916235 | 2148916238)) => n,
        _ => UNKNOWN,
    }
}

fn fail(op: &str, f: &Failure, profile_url: &str, url: &str) -> Value {
    eprintln!("[MicrosoftAuth] Error during {op} request: {}", f.message());
    let code = match f {
        Failure::Http { status: 404, .. } if url == profile_url => NO_PROFILE,
        Failure::Http { body, .. } => decipher(body),
        Failure::Transport { .. } => NETWORK,
        _ => UNKNOWN,
    };
    json!({ "data": null, "responseStatus": 1, "error": f.message(), "microsoftErrorCode": code })
}

/// A JS exception inside the original's `try`: no request was sent.
fn thrown(op: &str, what: &str) -> Value {
    eprintln!("[MicrosoftAuth] Error during {op} request: {what}");
    json!({ "data": null, "responseStatus": 1, "error": what, "microsoftErrorCode": UNKNOWN })
}

fn done(r: Result<(u16, Value), Failure>, op: &str, e: &Endpoints, url: &str) -> Value {
    match r {
        Ok((_, data)) => json!({ "data": data, "responseStatus": 0 }),
        Err(f) => fail(op, &f, &e.mc_profile, url),
    }
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

pub fn get_access_token(e: &Endpoints, code: Option<&Value>, refresh: bool, client_id: Option<&Value>) -> Value {
    let op = if refresh { "Get Refresh Token" } else { "Get Auth Token" };
    let mut form = vec![
        ("client_id", js_str(client_id)),
        ("scope", "XboxLive.signin offline_access".to_string()),
        ("redirect_uri", "https://login.microsoftonline.com/common/oauth2/nativeclient".to_string()),
    ];
    if refresh {
        form.push(("refresh_token", js_str(code)));
        form.push(("grant_type", "refresh_token".into()));
    } else {
        form.push(("code", js_str(code)));
        form.push(("grant_type", "authorization_code".into()));
    }
    done(send("POST", &e.token, &[], Body::Form(&form)), op, e, &e.token)
}

pub fn get_xbl_token(e: &Endpoints, access_token: Option<&Value>) -> Value {
    let body = json!({
        "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={}", js_str(access_token)) },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    done(send("POST", &e.xbl, &[], Body::Json(&body)), "Get XBL Token", e, &e.xbl)
}

pub fn get_xsts_token(e: &Endpoints, xbl: Option<&Value>) -> Value {
    if matches!(xbl, None | Some(Value::Null)) {
        return thrown("Get XSTS Token", "TypeError: Cannot read properties of null (reading 'Token')");
    }
    let token = xbl.and_then(|x| x.get("Token")).cloned().unwrap_or(Value::Null);
    let body = json!({
        "Properties": { "SandboxId": "RETAIL", "UserTokens": [token] },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    done(send("POST", &e.xsts, &[], Body::Json(&body)), "Get XSTS Token", e, &e.xsts)
}

pub fn get_mc_access_token(e: &Endpoints, xsts: Option<&Value>) -> Value {
    let first = xsts.and_then(|x| x.get("DisplayClaims")).and_then(|d| d.get("xui")).and_then(|x| x.get(0));
    let Some(first) = first.filter(|f| !f.is_null()) else {
        return thrown("Get MC Access Token", "TypeError: Cannot read properties of undefined (reading 'uhs')");
    };
    let identity = format!("XBL3.0 x={};{}", js_str(first.get("uhs")), js_str(xsts.and_then(|x| x.get("Token"))));
    let body = json!({ "identityToken": identity });
    done(send("POST", &e.mc_auth, &[], Body::Json(&body)), "Get MC Access Token", e, &e.mc_auth)
}

/// got retries GET twice on these statuses and on any network failure.
fn retryable(f: &Failure) -> bool {
    match f {
        Failure::Http { status, .. } => [408, 413, 429, 500, 502, 503, 504, 521, 522, 524].contains(status),
        Failure::Transport { .. } => true,
        Failure::Parse => false,
    }
}

pub fn get_mc_profile(e: &Endpoints, mc_access_token: Option<&Value>) -> Value {
    let auth = [("Authorization", format!("Bearer {}", js_str(mc_access_token)))];
    let mut attempt = 0u32;
    let r = loop {
        let r = send("GET", &e.mc_profile, &auth, Body::None);
        match &r {
            Err(f) if attempt < 2 && retryable(f) => {
                std::thread::sleep(Duration::from_millis(e.retry_base_ms << attempt));
                attempt += 1;
            }
            _ => break r,
        }
    };
    done(r, "Get MC Profile", e, &e.mc_profile)
}

pub fn call(e: &Endpoints, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let a = |i: usize| args.get(i);
    Ok(Some(match op {
        "getAccessToken" => get_access_token(e, a(0), truthy(a(1)), a(2)),
        "getXBLToken" => get_xbl_token(e, a(0)),
        "getXSTSToken" => get_xsts_token(e, a(0)),
        "getMCAccessToken" => get_mc_access_token(e, a(0)),
        "getMCProfile" => get_mc_profile(e, a(0)),
        other => return Err(format!("unknown microsoft op {other}")),
    }))
}
