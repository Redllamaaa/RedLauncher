//! Replays `fixtures/msauth_golden.json` (recorded from the Node originals by
//! `scripts/record-msauth-golden.js` against a scripted local mock) on the Rust port: results and
//! the exact requests sent. No real Microsoft/Xbox/Mojang server is contacted.
use redlauncher_lib::{microsoft, mojangrest};
use serde_json::{json, Value};
mod common;
use common::serve;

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
