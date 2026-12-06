//! Port of the former `authmanager.js`, checked against Node-recorded fixtures in `tests/authmanager_golden.rs`.
//! Account add/remove/validate on top of `config.rs`, `microsoft.rs` and `mojangrest.rs`; the config it
//! edits is the one the renderer's `ConfigManager` proxy reads, so nothing is copied back and forth.
//!
//! Every call settles like the original's promise, as an envelope the shim unwraps:
//! `{ ok: value|null }` (null = `undefined`), `{ displayable: { title, desc } }` (what the login views
//! show) or `{ error: message }` (a rejected `Error`). The config lock is never held across a request.
//! Differences: the original logs the whole authenticate response, tokens included, and so on error
//! objects; nothing is logged here. A token missing from a server reply is stored as `null`, where JS
//! left the key out, except a Mojang refresh reply without one, which counts as a failed refresh.
use crate::config::{self, ConfigManager};
use crate::lang::Lang;
use crate::{microsoft, mojangrest};
use serde_json::{json, Value};
use std::sync::Mutex;

pub struct Env<'a> {
    pub cfg: &'a Mutex<ConfigManager>,
    pub lang: &'a Lang,
    pub ms: &'a microsoft::Endpoints,
    pub mojang: &'a str,
    /// `AZURE_CLIENT_ID` from `ipcconstants.js`.
    pub client_id: &'a str,
    /// `new Date().getTime()`, read when the original reads it.
    pub now: &'a dyn Fn() -> f64,
}

enum Rej {
    Display(Value),
    Error(String),
}
impl From<String> for Rej {
    fn from(s: String) -> Self {
        Rej::Error(s)
    }
}
type R<T = Value> = Result<T, Rej>;

/// Runs `f` on the config; the lock is released before returning.
fn with<T>(e: &Env, f: impl FnOnce(&mut ConfigManager) -> Result<T, String>) -> R<T> {
    let mut g = e.cfg.lock().map_err(|x| Rej::Error(x.to_string()))?;
    Ok(f(&mut g)?)
}

fn type_error<T>() -> R<T> {
    Err(Rej::Error("TypeError".into()))
}

fn displayable(e: &Env, group: &str, key: &str) -> Rej {
    let q = |s: &str| e.lang.query_js(&format!("auth.{group}.error.{key}{s}"), None).ok().flatten().unwrap_or_default();
    Rej::Display(json!({ "title": q("Title"), "desc": q("Desc") }))
}

/// `mojangErrorDisplayable`, indexed by `MojangErrorCode` (0..=13).
fn mojang_err(e: &Env, code: usize) -> Rej {
    const KEYS: [&str; 14] = [
        "methodNotAllowed", "notFound", "accountMigrated", "invalidCredentials", "tooManyAttempts", "invalidToken", "tokenHasProfile",
        "credentialsMissing", "invalidSaltVersion", "unsupportedMediaType", "accountGone", "unreachable", "gameNotPurchased", "unknownError",
    ];
    displayable(e, "mojang", KEYS[code.min(13)])
}

/// `microsoftErrorDisplayable`; a code it does not know cannot come out of `microsoft.rs`.
fn ms_err(e: &Env, code: &Value) -> Rej {
    let key = match code.as_u64() {
        Some(1) => "noProfile",
        Some(2148916233) => "noXboxAccount",
        Some(2148916235) => "xblBanned",
        Some(2148916238) => "under18",
        _ => "unknown",
    };
    displayable(e, "microsoft", key)
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Null)
}

fn mojang(e: &Env, op: &str, args: &[Value]) -> Value {
    mojangrest::auth_call(e.mojang, op, args).ok().flatten().unwrap_or(Value::Null)
}

fn field(v: &Value, k: &str) -> Value {
    v.get(k).cloned().unwrap_or(Value::Null)
}

fn is_ok(r: &Value) -> bool {
    r["responseStatus"] == 0
}

/// JS `Number(v)` for the values a server reply or the config can hold.
fn to_num(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => *b as u8 as f64,
        Some(Value::String(s)) => config::js_number(s).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// `calculateExpiryDate`: 10 seconds early to avoid close calls. NaN (a reply without `expires_in`) stores `null`.
fn expiry(now: f64, expires_in: Option<&Value>) -> Value {
    config::num(now + (to_num(expires_in) - 10.0) * 1000.0)
}

// ---- Mojang ----

fn add_mojang_account(e: &Env, args: &[Value]) -> R {
    let inner = || -> R {
        let client = with(e, |c| c.get(&["clientToken"], false))?.unwrap_or(Value::Null);
        let resp = mojang(e, "authenticate", &[arg(args, 0), arg(args, 1), client]);
        if !is_ok(&resp) {
            return Err(mojang_err(e, resp["mojangErrorCode"].as_u64().unwrap_or(13) as usize));
        }
        let session = &resp["data"];
        let Some(profile) = session.get("selectedProfile").filter(|p| !p.is_null()) else {
            return Err(mojang_err(e, 12));
        };
        let (Some(id), Some(name), Some(username)) = (profile["id"].as_str(), profile["name"].as_str(), args.first().and_then(Value::as_str)) else {
            return type_error();
        };
        with(e, |c| {
            let ret = c.add_mojang_auth_account(id, field(session, "accessToken"), username, name)?;
            if c.get(&["clientToken"], false)?.map_or(true, |t| t.is_null()) {
                c.set(&["clientToken"], field(session, "clientToken"))?;
            }
            c.save()?;
            Ok(ret)
        })
    };
    // The original's `catch` turns anything thrown into the unknown error.
    inner().or_else(|r| match r {
        Rej::Error(_) => Err(mojang_err(e, 13)),
        d => Err(d),
    })
}

fn remove_mojang_account(e: &Env, args: &[Value]) -> R {
    let uuid = args.first().and_then(Value::as_str).unwrap_or_default();
    let Some(acc) = with(e, |c| c.get_auth_account(uuid))?.filter(|a| !a.is_null()) else {
        return type_error();
    };
    let client = with(e, |c| c.get(&["clientToken"], false))?.unwrap_or(Value::Null);
    if !is_ok(&mojang(e, "invalidate", &[field(&acc, "accessToken"), client])) {
        return Err(Rej::Error("Error while removing account".into()));
    }
    with(e, |c| {
        c.remove_auth_account(uuid)?;
        c.save()
    })?;
    Ok(Value::Null)
}

/// `Some(valid)`; `None` is the original's fall-through when the validate request itself fails
/// (the caller then drops the account).
fn validate_mojang(e: &Env, cur: &Value) -> R<Option<bool>> {
    let client = with(e, |c| c.get(&["clientToken"], false))?.unwrap_or(Value::Null);
    let resp = mojang(e, "validate", &[field(cur, "accessToken"), client.clone()]);
    if !is_ok(&resp) {
        return Ok(None);
    }
    if resp["data"] != json!(true) {
        let refreshed = mojang(e, "refresh", &[field(cur, "accessToken"), client]);
        if !is_ok(&refreshed) {
            return Ok(Some(false));
        }
        let Some(uuid) = cur["uuid"].as_str() else { return type_error() };
        // JS would store `undefined` (the key vanishes); a reply with no token is a failed refresh here.
        let Some(token) = refreshed["data"].get("accessToken").filter(|t| !t.is_null()) else { return Ok(Some(false)) };
        with(e, |c| {
            c.update_mojang_auth_account(uuid, token.clone())?;
            c.save()
        })?;
    }
    Ok(Some(true))
}

// ---- Microsoft ----

#[derive(PartialEq)]
enum Mode {
    Full,
    MsRefresh,
    McRefresh,
}

struct Flow {
    /// The token endpoint's reply data; null for `McRefresh`.
    access_token: Value,
    mc_token: Value,
    mc_profile: Value,
}

/// `fullMicrosoftAuthFlow`: `entry` is the auth code (Full), refresh token (MsRefresh) or MS access token (McRefresh).
fn flow(e: &Env, entry: Option<&Value>, mode: Mode) -> R<Flow> {
    let unknown = || ms_err(e, &json!(0));
    let step = |r: Value| if is_ok(&r) { Ok(r["data"].clone()) } else { Err(ms_err(e, &r["microsoftErrorCode"])) };
    let (access_token, raw) = if mode != Mode::McRefresh {
        let t = step(microsoft::get_access_token(e.ms, entry, mode == Mode::MsRefresh, Some(&json!(e.client_id))))?;
        if t.is_null() {
            return Err(unknown()); // `accessToken.access_token` threw
        }
        let raw = t.get("access_token").cloned();
        (t, raw)
    } else {
        (Value::Null, entry.cloned())
    };
    let xbl = step(microsoft::get_xbl_token(e.ms, raw.as_ref()))?;
    let xsts = step(microsoft::get_xsts_token(e.ms, Some(&xbl)))?;
    let mc_token = step(microsoft::get_mc_access_token(e.ms, Some(&xsts)))?;
    if mc_token.is_null() {
        return Err(unknown());
    }
    let mc_profile = step(microsoft::get_mc_profile(e.ms, mc_token.get("access_token")))?;
    Ok(Flow { access_token, mc_token, mc_profile })
}

fn add_microsoft_account(e: &Env, args: &[Value]) -> R {
    let f = flow(e, args.first(), Mode::Full)?;
    let now = (e.now)(); // after the requests, as the original
    let (Some(id), Some(name)) = (f.mc_profile["id"].as_str(), f.mc_profile["name"].as_str()) else {
        return type_error();
    };
    with(e, |c| {
        let ret = c.add_microsoft_auth_account(
            id,
            field(&f.mc_token, "access_token"),
            name,
            expiry(now, f.mc_token.get("expires_in")),
            field(&f.access_token, "access_token"),
            field(&f.access_token, "refresh_token"),
            expiry(now, f.access_token.get("expires_in")),
        )?;
        c.save()?;
        Ok(ret)
    })
}

fn remove_microsoft_account(e: &Env, args: &[Value]) -> R {
    let uuid = args.first().and_then(Value::as_str).unwrap_or_default();
    with(e, |c| {
        c.remove_auth_account(uuid)?;
        c.save()
    })?;
    Ok(Value::Null)
}

fn validate_microsoft(e: &Env, cur: &Value) -> R<bool> {
    let now = (e.now)();
    if !(now >= to_num(cur.get("expiresAt"))) {
        return Ok(true);
    }
    let Some(ms) = cur.get("microsoft").filter(|m| !m.is_null()) else { return type_error() };
    // Everything past here is the original's try/catch: any failure means "log in again".
    let refreshed = (|| -> R<()> {
        let Some(uuid) = cur["uuid"].as_str() else { return type_error() };
        if now >= to_num(ms.get("expires_at")) {
            let r = flow(e, ms.get("refresh_token"), Mode::MsRefresh)?;
            with(e, |c| {
                c.update_microsoft_auth_account(
                    uuid,
                    field(&r.mc_token, "access_token"),
                    field(&r.access_token, "access_token"),
                    field(&r.access_token, "refresh_token"),
                    expiry(now, r.access_token.get("expires_in")),
                    expiry(now, r.mc_token.get("expires_in")),
                )?;
                c.save()
            })
        } else {
            let r = flow(e, ms.get("access_token"), Mode::McRefresh)?;
            with(e, |c| {
                c.update_microsoft_auth_account(
                    uuid,
                    field(&r.mc_token, "access_token"),
                    field(ms, "access_token"),
                    field(ms, "refresh_token"),
                    field(ms, "expires_at"),
                    expiry(now, r.mc_token.get("expires_in")),
                )?;
                c.save()
            })
        }
    })();
    Ok(refreshed.is_ok())
}

fn validate_selected(e: &Env) -> R {
    let Some(cur) = with(e, |c| c.get_selected_account())?.filter(|a| !a.is_null()) else {
        return type_error();
    };
    if cur["type"] == "microsoft" {
        validate_microsoft(e, &cur).map(|v| json!(v))
    } else {
        validate_mojang(e, &cur).map(|v| v.map_or(Value::Null, |b| json!(b)))
    }
}

/// The renderer's `AuthManager.<op>(...args)`, as the envelope described at the top.
pub fn call(e: &Env, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let r = match op {
        "addMojangAccount" => add_mojang_account(e, args),
        "addMicrosoftAccount" => add_microsoft_account(e, args),
        "removeMojangAccount" => remove_mojang_account(e, args),
        "removeMicrosoftAccount" => remove_microsoft_account(e, args),
        "validateSelected" => validate_selected(e),
        other => return Err(format!("unknown authmanager op {other}")),
    };
    Ok(Some(match r {
        Ok(v) => json!({ "ok": v }),
        Err(Rej::Display(d)) => json!({ "displayable": d }),
        Err(Rej::Error(m)) => json!({ "error": m }),
    }))
}
