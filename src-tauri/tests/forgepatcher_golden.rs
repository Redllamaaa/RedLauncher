//! Replays tests/fixtures/forgepatcher_golden.json (recorded from app/assets/js/forgepatcher.js with
//! tests/record/forgepatcher_golden.js): same files and server; needsPatching, the commands it would run and its errors must match.
use redlauncher_lib::forgepatcher;
use serde_json::{json, Value};
use std::fs;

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

fn sub(v: &Value, dir: &str) -> Value {
    serde_json::from_str(&v.to_string().replace("{dir}", dir)).unwrap()
}

fn result(r: Result<Value, String>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e }),
    }
}

#[test]
fn replays_node_recording() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/forgepatcher_golden.json")).unwrap();
    for (n, s) in fixture["scenarios"].as_array().unwrap().iter().enumerate() {
        let name = s["name"].as_str().unwrap();
        let dir = std::env::temp_dir().join(format!("fpgold-rs-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let d = dir.to_str().unwrap();
        for (rel, spec) in s["files"].as_object().unwrap() {
            let p = dir.join("common").join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, spec.as_str().map(|t| t.as_bytes().to_vec()).unwrap_or_else(|| b64(spec["b64"].as_str().unwrap()))).unwrap();
        }
        let server = json!({ "rawServer": { "id": s["server"]["id"], "minecraftVersion": s["server"]["minecraftVersion"] }, "modules": s["server"]["modules"] });
        let input = json!({ "server": server, "cfg": { "commonDir": format!("{d}/common"), "javaExecutable": sub(&s["java"], d) } });
        let want = &s["expect"];
        assert_eq!(result(forgepatcher::needs_patching(&input, "linux").map(|b| json!(b))), want["needs"], "{name}: needsPatching");
        let (mut spawns, mut exits) = (vec![], s["exits"].as_array().unwrap().iter().map(|c| c.as_i64().unwrap()).collect::<Vec<_>>().into_iter());
        let got = forgepatcher::patch(&input, "linux", |cmd| {
            spawns.push(json!({ "cmd": cmd[0], "args": &cmd[1..], "cwd": null }));
            if exits.next().unwrap_or(0) == 0 { Ok(()) } else { Err("Unable to patch the game".into()) }
        });
        // the original resolves with undefined, which the recorder's JSON drops
        let got = got.map(|_| Value::Null);
        let got = if got.is_ok() { json!({}) } else { result(got) };
        assert_eq!(got.to_string().replace(d, "{dir}"), want["patch"].to_string(), "{name}: patch");
        assert_eq!(Value::Array(spawns).to_string().replace(d, "{dir}"), want["spawns"].to_string(), "{name}: spawned commands");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// `patch` really runs java: a script stands in for it, the exit code decides.
#[cfg(unix)]
#[test]
fn runs_java_and_fails_on_nonzero_exit() {
    use std::os::unix::fs::PermissionsExt;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/forgepatcher_golden.json")).unwrap();
    let s = &fixture["scenarios"][0];
    let dir = std::env::temp_dir().join(format!("fpspawn-rs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (rel, spec) in s["files"].as_object().unwrap() {
        let p = dir.join("common").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, spec.as_str().map(|t| t.as_bytes().to_vec()).unwrap_or_else(|| b64(spec["b64"].as_str().unwrap()))).unwrap();
    }
    let java = dir.join("common/bin/java");
    let server = json!({ "rawServer": { "id": "srv-1", "minecraftVersion": "1.16.5" }, "modules": s["server"]["modules"] });
    let input = json!({ "server": server, "cfg": { "commonDir": dir.join("common"), "javaExecutable": java } });
    for (code, ok) in [(0, true), (3, false)] {
        fs::write(&java, format!("#!/bin/sh\necho patched $1\nexit {code}\n")).unwrap();
        fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
        let r = forgepatcher::call("patch", &[input.clone()], "linux");
        assert_eq!(r.is_ok(), ok, "{r:?}");
        if !ok {
            assert_eq!(r.unwrap_err(), "Unable to patch the game");
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
