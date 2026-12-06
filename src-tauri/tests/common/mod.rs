//! Shared by the golden tests that replay recorded HTTP exchanges.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
/// Answers the n-th request with the n-th scripted response (404 after) and logs what it saw.
pub fn serve(responses: Vec<Value>) -> (u16, Arc<Mutex<Vec<Value>>>) {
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
