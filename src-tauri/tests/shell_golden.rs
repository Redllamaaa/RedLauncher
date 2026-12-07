use redlauncher_lib::shell::set_activity_args;
use serde_json::{json, Value};

// `tauri-plugin-updater` decides "update available" with `semver::Version` (remote > current).
#[test]
fn newer_matches_node_semver_gt() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/shell_golden.json")).unwrap();
    for c in &cases {
        let (a, b) = (c["a"].as_str().unwrap(), c["b"].as_str().unwrap());
        let gt = semver::Version::parse(a).unwrap() > semver::Version::parse(b).unwrap();
        assert_eq!(gt, c["gt"].as_bool().unwrap(), "gt({a}, {b})");
    }
}

// Hand-written from discord-rpc's `setActivity` (the discord-rpc-patch package is not installed
// here, so this is not recorded against Node).
#[test]
fn discord_activity_payload() {
    let act = json!({ "details": "Waiting", "state": "Server: TSMP", "largeImageKey": "big", "largeImageText": "Big", "smallImageKey": null,
        "startTimestamp": 1700000000000u64, "instance": false });
    assert_eq!(set_activity_args(&act, 7), json!({ "pid": 7, "activity": { "state": "Server: TSMP", "details": "Waiting",
        "timestamps": { "start": 1700000000000u64 }, "assets": { "large_image": "big", "large_text": "Big" }, "instance": false } }));
    // no images -> no `assets`
    assert!(set_activity_args(&json!({ "details": "d" }), 1)["activity"].get("assets").is_none());
}
