use redlauncher_lib::distroapi::{DistributionApi, Params};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const DIR: &str = "/tmp/rl_distroapi";

/// A tiny HTTP server that answers the n-th request with the n-th scripted response (404 after).
fn serve(responses: Vec<Value>) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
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
            let i = c.fetch_add(1, Ordering::SeqCst);
            let (status, body) = match responses.get(i) {
                Some(r) => (r["status"].as_u64().unwrap(), r["body"].as_str().unwrap().to_string()),
                None => (404, String::new()),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (port, count)
}

fn files(dir: &str) -> Value {
    if !Path::new(dir).exists() {
        return Value::Null;
    }
    let mut m = BTreeMap::new();
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        m.insert(e.file_name().to_string_lossy().to_string(), Value::String(fs::read_to_string(e.path()).unwrap()));
    }
    serde_json::to_value(m).unwrap()
}

#[test]
fn matches_node_distributionapi() {
    let scenarios: Vec<Value> = serde_json::from_str(include_str!("fixtures/distroapi_golden.json")).unwrap();
    for sc in &scenarios {
        let name = sc["name"].as_str().unwrap();
        let _ = fs::remove_dir_all(DIR);
        if sc.get("noDir").is_none() {
            fs::create_dir_all(DIR).unwrap();
        }
        if let Some(pre) = sc["pre"].as_object() {
            for (f, c) in pre {
                fs::write(format!("{DIR}/{f}"), c.as_str().unwrap()).unwrap();
            }
        }
        let (port, count) = serve(sc["responses"].as_array().unwrap().clone());
        let mut p = Params {
            launcher_dir: DIR.into(),
            common_dir: "/data/common".into(),
            instance_dir: "/data/instances".into(),
            remote_url: format!("http://127.0.0.1:{port}/distribution.json"),
            dev_mode: sc["devMode"].as_bool().unwrap_or(false),
            platform: "linux".into(),
            arch: "x64".into(),
        };
        let mut api = DistributionApi::default();
        api.retry_wait_unit = Some(Duration::from_millis(30)); // timing is not what is compared
        for (i, step) in sc["steps"].as_array().unwrap().iter().enumerate() {
            let op = step[0].as_str().unwrap();
            let want = &sc["res"][i];
            let got: Result<Option<Value>, String> = match op {
                "getDistribution" => api.get_distribution(&p),
                "getDistributionLocalLoadOnly" => api.get_distribution_local_load_only(&p),
                "refreshDistributionOrFallback" => api.refresh_distribution_or_fallback(&p),
                "toggleDevMode" => {
                    p.dev_mode = step[1].as_bool().unwrap();
                    Ok(None)
                }
                "isDevMode" => Ok(Some(Value::Bool(p.dev_mode))),
                other => panic!("unmapped op {other}"),
            };
            let ctx = format!("{name} step#{i} {op}");
            if want.get("throws").is_some() {
                let err = got.as_ref().expect_err(&format!("{ctx}: expected a throw, got {got:?}"));
                if want["name"] == "Error" && want["message"].as_str().unwrap_or("").starts_with("FATAL") {
                    assert_eq!(err, want["message"].as_str().unwrap(), "{ctx}");
                }
            } else if want.get("undef").is_some() {
                assert_eq!(got, Ok(None), "{ctx}");
            } else {
                assert_eq!(got.as_ref().map(|v| v.as_ref()), Ok(Some(&want["v"])), "{ctx}");
            }
        }
        assert_eq!(files(DIR), sc["files"], "{name}: files on disk");
        assert_eq!(count.load(Ordering::SeqCst) as u64, sc["requests"].as_u64().unwrap(), "{name}: requests made");
    }
}
