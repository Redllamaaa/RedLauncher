use redlauncher_lib::config::ConfigManager;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const ROOT: &str = "/tmp/rl_golden";

use redlauncher_lib::config::call;

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

#[test]
fn matches_node_configmanager() {
    std::env::set_var("RL_NO_KEYCHAIN", "1");
    let scenarios: Vec<Value> = serde_json::from_str(include_str!("fixtures/config_golden.json")).unwrap();
    let (home, launcher) = (format!("{ROOT}/home"), format!("{ROOT}/launcher"));
    let cfg_path = format!("{launcher}/config.json");
    let legacy = format!("{home}/.redlauncher/config.json");
    let mut total_ops = 0;
    for sc in &scenarios {
        let name = sc["name"].as_str().unwrap();
        let _ = fs::remove_dir_all(ROOT);
        fs::create_dir_all(&launcher).unwrap();
        if let Some(pre) = sc["pre"].as_str() {
            fs::write(&cfg_path, pre).unwrap();
        }
        if let Some(l) = sc["legacy"].as_str() {
            fs::create_dir_all(Path::new(&legacy).parent().unwrap()).unwrap();
            fs::write(&legacy, l).unwrap();
        }
        let mut cm = ConfigManager::new(Path::new(&launcher), Path::new(&home), sc["mem"].as_u64().unwrap());
        assert_eq!(sc["ops"][0]["res"]["v"], json!(cm.is_first_launch()), "{name}: isFirstLaunch");
        let loaded = cm.load();
        if sc.get("loadThrows").is_some() {
            assert!(loaded.is_err(), "{name}: load should throw");
            continue;
        }
        loaded.unwrap_or_else(|e| panic!("{name}: load failed: {e}"));
        assert_eq!(fs::read_to_string(&cfg_path).ok().as_deref(), sc["afterLoad"].as_str(), "{name}: file after load");
        assert_eq!(!Path::new(&legacy).exists(), sc["legacyGone"].as_bool().unwrap(), "{name}: legacy moved");
        for (i, op) in sc["ops"].as_array().unwrap().iter().enumerate().skip(1) {
            let (o, args) = (s(&op["op"]), op["args"].as_array().unwrap());
            let got = call(&mut cm, o, args);
            let want = &op["res"];
            let ctx = format!("{name} op#{i} {o}({args:?})");
            if want.get("throws").is_some() {
                assert!(got.is_err(), "{ctx}: expected a throw, got {got:?}");
            } else if want.get("undef").is_some() {
                assert_eq!(got, Ok(None), "{ctx}");
            } else {
                assert_eq!(got.as_ref().map(|v| v.as_ref()), Ok(Some(&want["v"])), "{ctx}");
            }
            total_ops += 1;
        }
        cm.save().unwrap();
        let want_final = sc["final"].as_str().unwrap();
        let got_final = fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(got_final, want_final, "{name}: final config.json");
    }
    assert!(total_ops > 1000, "only {total_ops} ops checked");
}
