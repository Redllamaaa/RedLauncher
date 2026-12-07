//! Replays tests/fixtures/dl_golden.json (recorded from helios-core's `dl`) against the Rust port: same scenarios, same scripted HTTP server.
//! Not compared (not deterministic in Node either): the order and values of `downloadProgress`
//! messages, and the files left behind after a failed queue.
use redlauncher_lib::dl::distro::DistroProcessor;
use redlauncher_lib::dl::engine::{self, Cfg};
use redlauncher_lib::dl::fileutil::validate_local_file;
use redlauncher_lib::dl::mojang::{Endpoints, MojangProcessor};
use redlauncher_lib::dl::repair::{error_message, Env, Receiver, Validate};
use redlauncher_lib::dl::{Asset, DlError, HashAlgo};
use redlauncher_lib::distribution;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn sha1_hex(b: &[u8]) -> String {
    Sha1::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The bytes of a scripted body: a string or `{b64}`.
fn body_bytes(v: &Value) -> Vec<u8> {
    match v {
        Value::String(s) => s.clone().into_bytes(),
        Value::Object(o) if o.contains_key("b64") => b64(o["b64"].as_str().unwrap()),
        _ => vec![],
    }
}

fn b64(s: &str) -> Vec<u8> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | T.iter().position(|t| *t == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn to_b64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Replace `{sha1:/path}` with the sha1 of that path's first scripted body (repeated, so a body can
/// refer to another that itself holds a token).
fn resolve_sha1(s: &mut Value) {
    for _ in 0..5 {
        let bodies: HashMap<String, Vec<u8>> = s["server"].as_object().map(|o| o.iter().map(|(k, l)| (k.clone(), body_bytes(&l[0]["body"]))).collect()).unwrap_or_default();
        let fix = |text: &str| -> String {
            let mut out = String::new();
            let mut rest = text;
            while let Some(i) = rest.find("{sha1:") {
                out.push_str(&rest[..i]);
                let end = rest[i..].find('}').unwrap() + i;
                let p = &rest[i + 6..end];
                let b = bodies.get(p).cloned().unwrap_or_default();
                if String::from_utf8_lossy(&b).contains("{sha1:") {
                    out.push_str(&rest[i..=end]);
                } else {
                    out.push_str(&sha1_hex(&b));
                }
                rest = &rest[end + 1..];
            }
            out.push_str(rest);
            out
        };
        if let Some(server) = s["server"].as_object_mut() {
            for l in server.values_mut() {
                for r in l.as_array_mut().unwrap() {
                    if let Some(b) = r["body"].as_str() {
                        r["body"] = json!(fix(b));
                    }
                }
            }
        }
        if let Some(files) = s["files"].as_object_mut() {
            for v in files.values_mut() {
                if let Some(t) = v.as_str() {
                    *v = json!(fix(t));
                }
            }
        }
    }
}

fn list_files(dir: &str) -> Value {
    fn walk(root: &std::path::Path, d: &std::path::Path, out: &mut BTreeMap<String, String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let buf = std::fs::read(&p).unwrap();
                let v = String::from_utf8(buf.clone()).unwrap_or_else(|_| format!("b64:{}", to_b64(&buf)));
                out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into(), v);
            }
        }
    }
    let mut m = BTreeMap::new();
    walk(dir.as_ref(), dir.as_ref(), &mut m);
    json!(m)
}

type Counts = Arc<Mutex<HashMap<String, u64>>>;

fn serve(listener: TcpListener, script: Value) -> Counts {
    let counts: Counts = Default::default();
    let c = counts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let (c, script) = (c.clone(), script.clone());
            std::thread::spawn(move || {
                let (mut buf, mut seen) = ([0u8; 4096], Vec::new());
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&seen);
                let path = line.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
                let n = {
                    let mut c = c.lock().unwrap();
                    let n = c.entry(path.clone()).or_insert(0);
                    *n += 1;
                    *n
                };
                let Some(list) = script.get(&path).and_then(Value::as_array) else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                };
                let r = &list[(n as usize - 1).min(list.len() - 1)];
                let body = body_bytes(&r["body"]);
                let truncate = r["truncate"].as_bool() == Some(true);
                let mut head = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n", r["status"], body.len() + if truncate { 100 } else { 0 });
                for (k, v) in r["headers"].as_object().into_iter().flatten() {
                    head += &format!("{k}: {}\r\n", v.as_str().unwrap());
                }
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(b"\r\n");
                let _ = s.write_all(&body);
                let _ = s.flush();
                if truncate {
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
        }
    });
    counts
}

fn err(e: &DlError) -> Value {
    json!({ "name": e.name(), "message": e.message })
}

fn asset_json(a: &Asset) -> Value {
    a.to_json()
}

fn run(s: &Value, base: &str, dir: &str) -> Value {
    let common = format!("{dir}/common");
    let launcher = format!("{dir}/launcher");
    let instances = format!("{dir}/instances");
    std::fs::create_dir_all(&launcher).unwrap();
    let endpoints = Endpoints { manifest: format!("{base}/manifest.json"), asset_resources: s["assetEndpoint"].as_str().map_or(format!("{base}/assets"), String::from) };
    let cfg = Cfg { retry_wait: Duration::ZERO };
    let mojang = |version: &str| {
        let mut m = MojangProcessor::new(&common, version, "linux", "x64");
        m.endpoints = endpoints.clone();
        m.retry_unit = Duration::ZERO;
        m
    };
    let mut r = json!({});
    match s["kind"].as_str().unwrap() {
        "fileutil" => {
            r["results"] = Value::Array(
                s["cases"].as_array().unwrap().iter().map(|c| {
                    let algo = HashAlgo::parse(c[1].as_str().unwrap()).unwrap();
                    json!(validate_local_file(&format!("{dir}/{}", c[0].as_str().unwrap()), algo, c[2].as_str()))
                }).collect(),
            );
        }
        "mojang" => {
            let mut p = mojang(s["version"].as_str().unwrap());
            let mut ops: Vec<Value> = vec![];
            for op in s["ops"].as_array().unwrap() {
                ops.push(match op.as_str().unwrap() {
                    "init" => match p.init() {
                        Ok(()) => json!({ "op": "init", "ok": true, "versionJson": p.version_json, "assetIndex": p.asset_index }),
                        Err(e) => json!({ "op": "init", "ok": false, "error": err(&e) }),
                    },
                    "getVersionJson" => match p.get_version_json() {
                        Ok(v) => json!({ "op": "getVersionJson", "ok": true, "value": v }),
                        Err(e) => json!({ "op": "getVersionJson", "ok": false, "error": err(&e) }),
                    },
                    _ => {
                        let mut stages = 0;
                        match p.validate(&mut || stages += 1) {
                            Ok(v) => json!({ "op": "validate", "ok": true, "stages": stages, "value": v.to_json() }),
                            Err(e) => json!({ "op": "validate", "ok": false, "error": err(&e) }),
                        }
                    }
                });
                if ops.last().unwrap()["ok"] == false {
                    break; // the recorder stops at the first error
                }
            }
            r["ops"] = Value::Array(ops);
        }
        "distro_index" => {
            let model = distribution::build(s["distro"].clone(), &common, &instances, "linux", "x64").unwrap();
            let p = DistroProcessor::new(&common, model, s["serverId"].as_str().unwrap());
            let mut ops = vec![];
            for op in s["ops"].as_array().unwrap() {
                let op = op.as_str().unwrap();
                let res: Result<Option<Value>, DlError> = match op {
                    "validate" => {
                        let mut stages = 0;
                        p.validate(&mut || stages += 1).map(|v| Some(json!({ "stages": stages, "value": { "distribution": v.iter().map(asset_json).collect::<Vec<_>>() } })))
                    }
                    "loadModLoaderVersionJson" => p.load_mod_loader_version_json().map(|v| Some(json!({ "value": v }))),
                    _ => p.post_download().map(|_| None),
                };
                ops.push(match res {
                    Ok(Some(mut v)) => {
                        let o = v.as_object_mut().unwrap();
                        let mut out = json!({ "op": op, "ok": true });
                        if let Some(st) = o.remove("stages") {
                            out["stages"] = st;
                        }
                        out["value"] = o.remove("value").unwrap();
                        out
                    }
                    Ok(None) => json!({ "op": op, "ok": true }),
                    Err(e) => json!({ "op": op, "ok": false, "error": err(&e) }),
                });
            }
            r["ops"] = Value::Array(ops);
        }
        "download_file" => {
            let events = Mutex::new(vec![]);
            let res = engine::download_file(s["url"].as_str().unwrap(), s["path"].as_str().unwrap(), &cfg, |p| events.lock().unwrap().push(p));
            let events = events.into_inner().unwrap();
            match res {
                Ok(()) => r["ok"] = json!(true),
                Err(e) => (r["ok"], r["error"]) = (json!(false), err(&e)),
            }
            let resets = events.iter().filter(|e| e.transferred == 0 && e.total == 0).count();
            r["resets"] = json!(resets);
            r["lastTransferred"] = json!(events.last().map_or(0, |e| e.transferred)); // got reports a first 0 event
            r["sleeps"] = json!(resets); // every retry waits once
        }
        "download_queue" => {
            let assets: Vec<Asset> = s["assets"].as_array().unwrap().iter().map(|a| Asset {
                id: a[0].as_str().unwrap().into(), path: a[1].as_str().unwrap().into(), url: a[2].as_str().unwrap().into(), size: a[3].as_u64().unwrap(), hash: None, algo: HashAlgo::Sha1,
            }).collect();
            let seen = Mutex::new(vec![]);
            let res = engine::download_queue(&assets, &cfg, &|n| seen.lock().unwrap().push(n));
            let seen = seen.into_inner().unwrap();
            match res {
                Ok(rec) => (r["received"], r["ok"]) = (json!(rec), json!(true)),
                Err(e) => (r["ok"], r["error"], r["skipFiles"]) = (json!(false), err(&e), json!(true)),
            }
            r["lastProgress"] = seen.last().map_or(Value::Null, |n| json!(n));
            r["monotonic"] = json!(seen.windows(2).all(|w| w[1] >= w[0]));
        }
        "repair" => {
            if !s["distro"].is_null() {
                std::fs::write(format!("{launcher}/distribution.json"), s["distro"].to_string()).unwrap();
            }
            let mut rc = Receiver::new(Env { platform: "linux".into(), arch: "x64".into(), endpoints, retry_unit: Duration::ZERO, cfg: cfg.clone() });
            let msgs = Mutex::new(vec![]);
            let send = |m: Value| msgs.lock().unwrap().push(m);
            for step in s["steps"].as_array().unwrap() {
                let res = if step == "validate" {
                    rc.validate(&Validate { launcher_dir: launcher.clone(), common_dir: common.clone(), instance_dir: instances.clone(), server_id: s["serverId"].as_str().unwrap().into(), dev_mode: false }, &send)
                } else {
                    rc.download(&send)
                };
                if let Err(e) = res {
                    send(error_message(&e));
                    r["skipFiles"] = json!(true);
                    break;
                }
            }
            r["messages"] = Value::Array(msgs.into_inner().unwrap());
        }
        k => panic!("unknown kind {k}"),
    }
    r
}

/// Drop what is not comparable: node's error `code`/`status`, and download progress values.
fn comparable(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if o.contains_key("name") && o.contains_key("message") {
                o.remove("code");
                o.remove("status");
            }
            for x in o.values_mut() {
                comparable(x);
            }
        }
        Value::Array(a) => {
            a.retain(|m| m["response"] != "downloadProgress");
            a.iter_mut().for_each(comparable);
        }
        _ => {}
    }
}

#[test]
fn dl_matches_node() {
    let fixture: Value = serde_json::from_slice(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dl_golden.json")).unwrap()).unwrap();
    let only = std::env::var("DL_ONLY").ok();
    let mut failed = vec![];
    for sc in fixture["scenarios"].as_array().unwrap() {
        let name = sc["name"].as_str().unwrap();
        if only.as_deref().map_or(false, |o| !name.contains(o)) {
            continue;
        }
        let dir = std::env::temp_dir().join(format!("dlgold-rs-{}", sha1_hex(name.as_bytes())));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.to_string_lossy().to_string();
        // bind first: the server's port goes into the scenario text
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let mut s: Value = serde_json::from_str(&sc["in"].to_string().replace("{base}", &base).replace("{dir}", &dir)).unwrap();
        resolve_sha1(&mut s);
        // materialize the local files, then drop the `hide`n paths from the server
        for (rel, spec) in s["files"].as_object().cloned().unwrap_or_default() {
            let p = format!("{dir}/{rel}");
            std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
            let body = match spec.get("from").and_then(Value::as_str) {
                Some(from) => body_bytes(&s["server"][from][0]["body"]),
                None => body_bytes(&spec),
            };
            std::fs::write(p, body).unwrap();
        }
        let mut script = s["server"].clone();
        for h in s["hide"].as_array().into_iter().flatten() {
            script.as_object_mut().unwrap().remove(h.as_str().unwrap());
        }
        let counts = serve(listener, script);
        let mut out = run(&s, &base, &dir);
        std::thread::sleep(Duration::from_millis(300));
        if out["skipFiles"] == true {
            out["requests"] = Value::Null;
            out["files"] = Value::Null;
        } else {
            out["requests"] = json!(*counts.lock().unwrap());
            out["files"] = list_files(&dir);
        }
        out.as_object_mut().unwrap().remove("skipFiles");
        let mut got: Value = serde_json::from_str(&out.to_string().replace(&base, "{base}").replace(&dir, "{dir}")).unwrap();
        let mut want = sc["out"].clone();
        want.as_object_mut().unwrap().remove("skipFiles");
        if sc["in"]["kind"] == "repair" {
            want.as_object_mut().unwrap().remove("sleeps");
        }
        if sc["in"]["kind"] == "download_queue" && want["ok"] == false {
            // the port stops the other downloads after the first failure; the original lets them run
            got.as_object_mut().unwrap().remove("lastProgress");
            want.as_object_mut().unwrap().remove("lastProgress");
        }
        if sc["in"]["kind"] == "download_file" && want["ok"] == false {
            // the port downloads to `<file>.part` and removes it on failure; the original left the cut-off file
            want["files"] = serde_json::json!({});
        }
        comparable(&mut got);
        comparable(&mut want);
        if got != want {
            failed.push(format!("--- {name}\nwant {}\n got {}", short(&want), short(&got)));
        }
    }
    assert!(failed.is_empty(), "{} scenarios differ:\n{}", failed.len(), failed.join("\n"));
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 1800 { format!("{}...", &s[..1800]) } else { s }
}

#[test]
fn api_reports_errors_as_receiver_messages() {
    use redlauncher_lib::dl::api::{call, State};
    let st = State::default();
    let d = std::env::temp_dir().join("dlapi-empty").to_string_lossy().to_string();
    let a: Vec<Value> = [&d, &d, &d, "srv"].iter().map(|s| json!(s)).chain([json!(false)]).collect();
    let r = call(&st, "validate", &a, "linux", "x64").unwrap().unwrap();
    assert_eq!(r["error"]["response"], "error"); // no distribution.json: what the renderer rejects with
    assert_eq!(call(&st, "drain", &[], "linux", "x64").unwrap().unwrap(), json!([]));
    assert_eq!(call(&st, "validateLocalFile", &[json!("/nonexistent"), json!("sha1"), Value::Null], "linux", "x64").unwrap().unwrap(), json!(false));
}
