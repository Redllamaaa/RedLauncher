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

fn input_of(s: &Value, d: &str) -> Value {
    let (platform, arch) = (s["platform"].as_str().unwrap(), s["arch"].as_str().unwrap());
    let (common, instances) = (format!("{d}/common"), format!("{d}/instances"));
    let model = distribution::build(s["raw"].clone(), &common, &instances, platform, arch).unwrap();
    let mut cfg = s["cfg"].clone();
    cfg["commonDir"] = json!(common);
    cfg["instanceDir"] = json!(instances);
    json!({
        "server": model["servers"][0], "vanillaManifest": s["vanilla"], "modManifest": s["modManifest"], "authUser": s["auth"],
        "launcherVersion": s["launcherVersion"], "tempNativePath": sub(&s["tempNativePath"], d), "cfg": cfg,
        "env": { "platform": platform, "arch": arch, "osRelease": s["osRelease"], "appJsDir": "{assets}/js" },
    })
}

/// The spawn path: `echo` stands in for java and prints the arguments; its output and exit come back through `drain`.
#[cfg(unix)]
#[test]
fn spawns_and_reports_output_and_exit() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/processbuilder_golden.json")).unwrap();
    let s = fixture["scenarios"].as_array().unwrap().iter().find(|s| s["name"] == "forge 1.16.5 linux").unwrap();
    let dir = std::env::temp_dir().join(format!("pbspawn-rs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (rel, spec) in s["files"].as_object().unwrap() {
        let p = dir.join("common").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b64(spec["b64"].as_str().unwrap())).unwrap();
    }
    let mut input = input_of(s, dir.to_str().unwrap());
    input["cfg"]["javaExecutable"] = json!("echo");
    input["cfg"]["tempNativeFolder"] = json!("pbspawn-natives");
    let st = processbuilder::State::default();
    let id = processbuilder::call(&st, "build", &[input], "linux", "x64", "").unwrap().unwrap();
    let (mut out, mut code) = (String::new(), None);
    for _ in 0..100 {
        for ev in processbuilder::call(&st, "drain", &[id.clone()], "linux", "x64", "").unwrap().unwrap().as_array().unwrap() {
            if let Some(d) = ev["data"].as_str() {
                assert_eq!(ev["stream"], "stdout");
                out += d;
            } else {
                code = Some(ev["close"].clone());
            }
        }
        if code.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(code, Some(json!(0)));
    assert!(out.contains("cpw.mods.modlauncher.Launcher --username Steve"), "{out}");
    let _ = fs::remove_dir_all(&dir);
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
        let input = input_of(s, d);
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

/// Not recorded from Node (the original has no such rule): a manifest that unpacks natives into
/// `${natives_directory}/java` gets the natives jars on the classpath.
#[test]
fn natives_jars_join_the_classpath_when_the_game_unpacks_them() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/processbuilder_golden.json")).unwrap();
    let s = fixture["scenarios"].as_array().unwrap().iter().find(|s| s["name"] == "fabric 1.20.1 linux").unwrap();
    let dir = std::env::temp_dir().join(format!("pbnat-rs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for (rel, spec) in s["files"].as_object().unwrap() {
        let p = dir.join("common").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, spec.as_str().map(|t| t.as_bytes().to_vec()).unwrap_or_else(|| b64(spec["b64"].as_str().unwrap()))).unwrap();
    }
    let cp_of = |input: &Value| {
        let args = processbuilder::build(input).unwrap();
        let a = args.as_array().unwrap();
        a[a.iter().position(|x| x == "-cp").unwrap() + 1].as_str().unwrap().to_string()
    };
    let mut input = input_of(s, dir.to_str().unwrap());
    assert!(!cp_of(&input).contains("natives-"), "recorded behaviour: natives are only extracted");
    input["vanillaManifest"] = serde_json::from_str(&input["vanillaManifest"].to_string().replace("${natives_directory}", "${natives_directory}/java")).unwrap();
    assert!(cp_of(&input).contains("natives-linux.jar"), "natives jars on the classpath");
    let _ = fs::remove_dir_all(&dir);
}
