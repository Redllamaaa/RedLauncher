use redlauncher_lib::mojangrest::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Answers the n-th request with the n-th scripted response (404 after).
fn serve(responses: Vec<Value>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let mut buf = [0u8; 4096];
            let mut seen = Vec::new();
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => seen.extend_from_slice(&buf[..n]),
                }
            }
            let i = count.fetch_add(1, Ordering::SeqCst);
            let (status, body) = match responses.get(i) {
                Some(r) => (r["status"].as_u64().unwrap(), r["body"].as_str().unwrap().to_string()),
                None => (404, String::new()),
            };
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    port
}

#[test]
fn matches_node_mojang_status() {
    let g: Value = serde_json::from_str(include_str!("fixtures/mojangrest_golden.json")).unwrap();
    for sc in g["scenarios"].as_array().unwrap() {
        let url = if sc["refused"].as_bool().unwrap() {
            "http://127.0.0.1:1/".to_string()
        } else {
            format!("http://127.0.0.1:{}/", serve(sc["responses"].as_array().unwrap().clone()))
        };
        let mut api = MojangRest::default();
        for (k, want) in sc["results"].as_array().unwrap().iter().enumerate() {
            assert_eq!(&api.status(&url), want, "{} call {k}", sc["name"]);
        }
    }
}

#[test]
fn matches_node_defaults_and_hex() {
    let g: Value = serde_json::from_str(include_str!("fixtures/mojangrest_golden.json")).unwrap();
    assert_eq!(json!(default_statuses()), g["defaults"]);
    for h in g["hex"].as_array().unwrap() {
        assert_eq!(status_to_hex(h[0].as_str().unwrap()), h[1].as_str().unwrap(), "{}", h[0]);
    }
}
