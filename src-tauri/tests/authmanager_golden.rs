//! Replays `fixtures/authmanager_golden.json` (recorded from the former `authmanager.js`
//! against a scripted local mock and a temp launcher dir) on the
//! Rust port: what each call settles with, the exact requests sent and the config file left on disk.
//! No real Microsoft/Xbox/Mojang server is contacted.
use redlauncher_lib::{authmanager, config::ConfigManager, lang::Lang, microsoft};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Mutex};

mod common;
use common::serve;

const NOW: f64 = 1700000000000.0; // the recorder's frozen `new Date()`
const AZURE_CLIENT_ID: &str = "8cfd1566-d58e-4f37-a609-ef86fd2ab1a8"; // ipcconstants.js

#[test]
fn matches_node_authmanager() {
    std::env::set_var("RL_NO_KEYCHAIN", "1");
    let g: Vec<Value> = serde_json::from_str(include_str!("fixtures/authmanager_golden.json")).unwrap();
    let lang = Lang::setup().unwrap();
    let root = std::env::temp_dir().join(format!("rl_authmanager_golden_{}", std::process::id()));
    let root = root.to_str().unwrap();
    for sc in &g {
        let name = sc["name"].as_str().unwrap();
        if name.to_lowercase().contains("mojang") || sc.to_string().contains("Mojang") {
            continue; // Mojang accounts were removed
        }
        let (port, seen) = serve(sc["responses"].as_array().unwrap().clone());
        let base = if sc["refused"] == true {
            "http://127.0.0.1:1".to_string()
        } else if sc["hostNotFound"] == true {
            "http://nonexistent.invalid".to_string()
        } else {
            format!("http://127.0.0.1:{port}")
        };
        let _ = fs::remove_dir_all(root);
        let (home, launcher) = (format!("{root}/home"), format!("{root}/launcher"));
        fs::create_dir_all(&launcher).unwrap();
        let cfg_path = format!("{launcher}/config.json");
        fs::write(&cfg_path, sc["config"].to_string()).unwrap();
        let mut cm = ConfigManager::new(Path::new(&launcher), Path::new(&home), 8 << 30);
        cm.load().unwrap();
        let cfg = Mutex::new(cm);
        let ms = microsoft::Endpoints {
            token: format!("{base}/token"),
            xbl: format!("{base}/xbl"),
            xsts: format!("{base}/xsts"),
            mc_auth: format!("{base}/mcauth"),
            mc_profile: format!("{base}/profile"),
            retry_base_ms: 5,
        };
        let env = authmanager::Env { cfg: &cfg, lang: &lang, ms: &ms, client_id: AZURE_CLIENT_ID, now: &|| NOW };
        for (i, call) in sc["calls"].as_array().unwrap().iter().enumerate() {
            let call = call.as_array().unwrap();
            let got = authmanager::call(&env, call[0].as_str().unwrap(), &call[1..]).unwrap().unwrap();
            // The recorder keeps a rejected Error's class only: its message is got's, not ours.
            let shape = match (got.get("ok"), got.get("displayable"), got.get("error")) {
                (Some(Value::Null), ..) => json!({ "undef": true }),
                (Some(v), ..) => json!({ "resolved": v }),
                (_, Some(d), _) => json!({ "rejected": d }),
                _ => json!("error"),
            };
            let want = &sc["results"][i];
            let want = if want.get("rejectedError").is_some() { json!("error") } else { want.clone() };
            assert_eq!(shape, want, "{name}: call {i}");
        }
        assert_eq!(Value::Array(seen.lock().unwrap().clone()), sc["requests"], "{name}: requests");
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), sc["finalConfig"].as_str().unwrap(), "{name}: config on disk");
    }
    let _ = fs::remove_dir_all(root);
}
