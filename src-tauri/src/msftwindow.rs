//! The Microsoft login/logout windows `index.js` opened as Electron `BrowserWindow`s: a webview on
//! Microsoft's pages whose navigation is watched. `call` blocks until the window finishes, so the
//! renderer calls it with an async `fetch` and gets the arguments of the `MSFT_AUTH_REPLY_*` message.
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const REDIRECT_URI_PREFIX: &str = "https://login.microsoftonline.com/common/oauth2/nativeclient?";
const LOGOUT_DONE_PREFIX: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/logoutsession";
const SUCCESS: &str = "MSFT_AUTH_REPLY_SUCCESS";
const ERROR: &str = "MSFT_AUTH_REPLY_ERROR";
const ALREADY_OPEN: &str = "MSFT_AUTH_ERR_ALREADY_OPEN";
const NOT_FINISHED: &str = "MSFT_AUTH_ERR_NOT_FINISHED";

/// The query of the redirect as `{ key: value }` (the last of a repeated key wins), or `None` if
/// `uri` is not the redirect.
pub fn redirect_query(uri: &str) -> Option<Value> {
    if !uri.starts_with(REDIRECT_URI_PREFIX) {
        return None;
    }
    let url = Url::parse(uri).ok()?;
    let mut map = Map::new();
    for (k, v) in url.query_pairs() {
        map.insert(k.into_owned(), json!(v));
    }
    Some(Value::Object(map))
}

fn authorize_url(client_id: &str) -> String {
    format!("https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize?prompt=select_account&client_id={client_id}&response_type=code&scope=XboxLive.signin%20offline_access&redirect_uri=https://login.microsoftonline.com/common/oauth2/nativeclient")
}

/// `op` is `login` (args: clientId) or `logout` (args: uuid, isLastAccount). Returns the reply arguments.
pub fn call(app: &AppHandle, title: &str, op: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let (label, url) = match op {
        "login" => ("msft-login", authorize_url(args.first().and_then(Value::as_str).unwrap_or_default())),
        "logout" => ("msft-logout", "https://login.microsoftonline.com/common/oauth2/v2.0/logout".to_string()),
        other => return Err(format!("unknown msft window op {other}")),
    };
    // Held from the check to the end of `build()` so two quick calls cannot both see no window.
    static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if app.get_webview_window(label).is_some() {
        return Ok(Some(json!([ERROR, ALREADY_OPEN])));
    }
    let login = op == "login";
    let (tx, rx) = mpsc::channel::<Value>();
    let sent = Arc::new(AtomicBool::new(false)); // one reply per window
    let reached_end = Arc::new(AtomicBool::new(false)); // logout: the logout page was reached
    let reply = {
        let (tx, sent) = (tx.clone(), sent.clone());
        move |v: Value| {
            if !sent.swap(true, Ordering::SeqCst) {
                let _ = tx.send(v);
            }
        }
    };
    let (nav_reply, nav_end, logout_args) = (reply.clone(), reached_end.clone(), args.to_vec());
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url.parse().map_err(|e| format!("{e}"))?))
        .title(title)
        .inner_size(520.0, 600.0)
        .background_color(tauri::window::Color(0x22, 0x22, 0x22, 0xff))
        .on_navigation(move |u| {
            if login {
                if let Some(q) = redirect_query(u.as_str()) {
                    nav_reply(json!([SUCCESS, q]));
                    return false; // the nativeclient page itself is of no use
                }
            } else if u.as_str().starts_with(LOGOUT_DONE_PREFIX) && !nav_end.swap(true, Ordering::SeqCst) {
                // Electron gave the logout page 5 s to clear the session before replying.
                let (r, logout_args) = (nav_reply.clone(), logout_args.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    r(json!([SUCCESS, logout_args.first().cloned().unwrap_or(Value::Null), logout_args.get(1).cloned().unwrap_or(Value::Null)]));
                });
            }
            true
        })
        .build()
        .map_err(|e| e.to_string())?;
    drop(opening);
    let (close_reply, close_end, close_args) = (reply, reached_end, args.to_vec());
    win.on_window_event(move |e| {
        if let WindowEvent::Destroyed = e {
            if login || !close_end.load(Ordering::SeqCst) {
                close_reply(json!([ERROR, NOT_FINISHED]));
            } else {
                close_reply(json!([SUCCESS, close_args.first().cloned().unwrap_or(Value::Null), close_args.get(1).cloned().unwrap_or(Value::Null)]));
            }
        }
    });
    let out = rx.recv().map_err(|e| e.to_string())?;
    let _ = win.destroy(); // no-op if the user already closed it
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_parsing() {
        let q = redirect_query("https://login.microsoftonline.com/common/oauth2/nativeclient?code=FAKE_CODE&lc=1033").unwrap();
        assert_eq!(q, json!({ "code": "FAKE_CODE", "lc": "1033" }));
        let e = redirect_query("https://login.microsoftonline.com/common/oauth2/nativeclient?error=access_denied&error_description=The%20user%20said%20no").unwrap();
        assert_eq!(e, json!({ "error": "access_denied", "error_description": "The user said no" }));
        assert_eq!(redirect_query("https://login.microsoftonline.com/common/oauth2/nativeclient"), None);
        assert_eq!(redirect_query("https://example.com/?code=x"), None);
    }
}
