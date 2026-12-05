use redlauncher_lib::statusping::get_server_status;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Runs one recorded scenario against a mock server that sends the scripted chunks.
fn run(sc: &Value) -> (Value, String) {
    let received = Arc::new(Mutex::new(Vec::<u8>::new()));
    let port = if sc["refused"].as_bool().unwrap() {
        1
    } else {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let chunks: Vec<Vec<u8>> = sc["chunks"].as_array().unwrap().iter().map(|c| unhex(c.as_str().unwrap())).collect();
        let rec = received.clone();
        std::thread::spawn(move || {
            let Ok((mut s, _)) = listener.accept() else { return };
            let mut buf = [0u8; 4096];
            // The client sends the handshake and the request as two writes: read until quiet.
            s.set_read_timeout(Some(Duration::from_millis(150))).ok();
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    return;
                }
                rec.lock().unwrap().extend_from_slice(&buf[..n]);
            }
            s.set_nodelay(true).ok();
            for c in chunks {
                if s.write_all(&c).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            // Keep the socket open (like the Node mock) until the client is done.
            std::thread::sleep(Duration::from_secs(7));
        });
        port
    };
    let res = match get_server_status(47, "127.0.0.1", port) {
        Ok(mut v) => {
            let had = v.is_array() || v.get("retrievedAt").is_some_and(Value::is_number);
            if let Some(m) = v.as_object_mut() {
                m.remove("retrievedAt");
            }
            json!({ "ok": v, "had": had })
        }
        Err(e) => json!({ "err": regex::Regex::new(r"127\.0\.0\.1:\d+").unwrap().replace_all(&e, "127.0.0.1:{port}") }),
    };
    let got = hex(&received.lock().unwrap()).replace(&format!("{port:04x}"), "pppp");
    (res, got)
}

#[test]
fn matches_node_server_status() {
    let g: Vec<Value> = serde_json::from_str(include_str!("fixtures/statusping_golden.json")).unwrap();
    // The three timeout scenarios take 5 s each, so run every scenario on its own thread.
    let handles: Vec<_> = g.into_iter().map(|sc| std::thread::spawn(move || (sc.clone(), run(&sc)))).collect();
    for h in handles {
        let (sc, (res, received)) = h.join().unwrap();
        assert_eq!(res, sc["res"], "{}", sc["name"]);
        assert_eq!(received, sc["received"].as_str().unwrap(), "handshake bytes: {}", sc["name"]);
    }
}
