//! Replays `fixtures/msauth_golden.json` (recorded from the Node originals by
//! `scripts/record-msauth-golden.js` against a scripted local mock) on the Rust port: results and
//! the exact requests sent. No real Microsoft/Xbox/Mojang server is contacted.
use redlauncher_lib::{microsoft, mojangrest};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Answers the n-th request with the n-th scripted response (404 after) and logs what it saw.
fn serve(responses: Vec<Value>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let mut buf = [0u8; 4096];
            let mut raw = Vec::new();
            let head_end = loop {
                if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break raw.len(),
                    Ok(n) => raw.extend_from_slice(&buf[..n]),
                }
            };
            let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
            let mut lines = head.split("\r\n");
            let mut first = lines.next().unwrap_or("").split(' ');
            let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
            let mut headers = serde_json::Map::new();
            let mut len = 0usize;
            for l in lines {
                if let Some((k, v)) = l.split_once(':') {
                    let (k, v) = (k.trim().to_lowercase(), v.trim().to_string());
                    if k == "content-length" {
                        len = v.parse().unwrap_or(0);
                    }
                    if ["content-type", "accept", "authorization"].contains(&k.as_str()) {
                        headers.insert(k, json!(v));
                    }
                }
            }
            while raw.len() < head_end + len {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => raw.extend_from_slice(&buf[..n]),
                }
            }
            let text = String::from_utf8_lossy(&raw[head_end..]).to_string();
            let is_json = headers.get("content-type").and_then(Value::as_str).is_some_and(|c| c.starts_with("application/json"));
            let body = if is_json && !text.is_empty() { serde_json::from_str(&text).unwrap() } else { json!(text) };
            let i = {
                let mut l = log.lock().unwrap();
                l.push(json!({ "method": method, "path": path, "headers": headers, "body": body }));
                l.len() - 1
            };
            let (status, body) = match responses.get(i) {
                Some(r) => (r["status"].as_u64().unwrap(), r["body"].as_str().unwrap().to_string()),
                None => (404, String::new()),
            };
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (port, seen)
}

/// What the recorder's `norm` keeps.
fn norm(r: &Value) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("responseStatus".into(), r["responseStatus"].clone());
    o.insert("error".into(), json!(r.get("error").is_some()));
    for k in ["data", "microsoftErrorCode", "mojangErrorCode", "isInternalError"] {
        if let Some(v) = r.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
    Value::Object(o)
}

#[test]
fn matches_node_microsoft_and_mojang_auth() {
    let g: Value = serde_json::from_str(include_str!("fixtures/msauth_golden.json")).unwrap();
    for sc in g["scenarios"].as_array().unwrap() {
        let name = sc["name"].as_str().unwrap();
        let (port, seen) = serve(sc["responses"].as_array().unwrap().clone());
        let base = if sc["refused"].as_bool() == Some(true) {
            "http://127.0.0.1:1".to_string()
        } else if sc["hostNotFound"].as_bool() == Some(true) {
            "http://nonexistent.invalid".to_string()
        } else {
            format!("http://127.0.0.1:{port}")
        };
        let args = sc["args"].as_array().unwrap();
        let op = sc["op"].as_str().unwrap();
        let got = if sc["api"] == "ms" {
            let e = microsoft::Endpoints {
                token: format!("{base}/token"),
                xbl: format!("{base}/xbl"),
                xsts: format!("{base}/xsts"),
                mc_auth: format!("{base}/mcauth"),
                mc_profile: format!("{base}/profile"),
                retry_base_ms: 5,
            };
            microsoft::call(&e, op, args).unwrap().unwrap()
        } else {
            mojangrest::auth_call(&format!("{base}/auth"), op, args).unwrap().unwrap()
        };
        assert_eq!(norm(&got), sc["returned"], "{name}");
        assert_eq!(Value::Array(seen.lock().unwrap().clone()), sc["requests"], "{name}: requests");
    }
}
