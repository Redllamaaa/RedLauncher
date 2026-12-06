//! Replays tests/fixtures/processbuilder_golden.json (recorded from app/assets/js/processbuilder.js
//! with tests/record/processbuilder_golden.js) against the Rust port: same distribution, manifests,
//! config and files; the arguments and the files it writes must match.
use redlauncher_lib::{distribution, processbuilder};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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

fn walk(d: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, root, out);
        } else {
            out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into(), fs::read_to_string(&p).unwrap());
        }
    }
}

/// Mirrors the recorder's `sub` (`{dir}` -> temp dir) on any JSON value.
fn sub(v: &Value, dir: &str) -> Value {
    serde_json::from_str(&v.to_string().replace("{dir}", dir)).unwrap()
}

#[test]
fn replays_node_recording() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/processbuilder_golden.json")).unwrap();
    for (n, s) in fixture["scenarios"].as_array().unwrap().iter().enumerate() {
        let name = s["name"].as_str().unwrap();
        let dir = std::env::temp_dir().join(format!("pbgold-rs-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let d = dir.to_str().unwrap();
        for (rel, spec) in s["files"].as_object().unwrap() {
            let p = dir.join("common").join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, spec.as_str().map(|t| t.as_bytes().to_vec()).unwrap_or_else(|| b64(spec["b64"].as_str().unwrap()))).unwrap();
        }
        let (platform, arch) = (s["platform"].as_str().unwrap(), s["arch"].as_str().unwrap());
        let (common, instances) = (format!("{d}/common"), format!("{d}/instances"));
        let model = distribution::build(s["raw"].clone(), &common, &instances, platform, arch).unwrap();
        let mut cfg = s["cfg"].clone();
        cfg["commonDir"] = json!(common);
        cfg["instanceDir"] = json!(instances);
        let input = json!({
            "server": model["servers"][0], "vanillaManifest": s["vanilla"], "modManifest": s["modManifest"], "authUser": s["auth"],
            "launcherVersion": s["launcherVersion"], "tempNativePath": sub(&s["tempNativePath"], d), "cfg": cfg,
            "env": { "platform": platform, "arch": arch, "osRelease": s["osRelease"], "appJsDir": "{assets}/js" },
        });
        let got = processbuilder::build(&input);
        let want = &s["expect"];
        if want["error"] == json!(true) {
            assert!(got.is_err(), "{name}: the original throws, the port returned {got:?}");
        } else {
            assert_eq!(got.unwrap_or_else(|e| panic!("{name}: {e}")), sub(&want["args"], d), "{name}: arguments");
            let (mut game, mut tmp) = (BTreeMap::new(), BTreeMap::new());
            walk(&dir.join("instances/srv-1"), &dir.join("instances/srv-1"), &mut game);
            walk(&dir.join("tmp"), &dir.join("tmp"), &mut tmp);
            let norm = |m: &BTreeMap<String, String>| serde_json::from_str::<Value>(&serde_json::to_string(m).unwrap().replace(d, "{dir}")).unwrap();
            assert_eq!(norm(&game), want["game"], "{name}: files in the game dir");
            assert_eq!(norm(&tmp), want["natives"], "{name}: extracted natives");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
