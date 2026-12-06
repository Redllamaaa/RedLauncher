use redlauncher_lib::shell::{pick_update, set_activity_args, trash_item};
use serde_json::{json, Value};

#[test]
fn newer_matches_node_semver_gt() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/shell_golden.json")).unwrap();
    for c in &cases {
        let (a, b) = (c["a"].as_str().unwrap(), c["b"].as_str().unwrap());
        let rel = json!([{ "tag_name": format!("v{a}"), "prerelease": true, "html_url": "u" }]);
        assert_eq!(pick_update(&rel, b, true).is_some(), c["gt"].as_bool().unwrap(), "gt({a}, {b})");
    }
}

#[test]
fn picks_newest_allowed_release() {
    let rels = json!([
        { "tag_name": "v2.3.0", "draft": true, "html_url": "draft" },
        { "tag_name": "v2.2.0-beta.1", "prerelease": true, "html_url": "beta" },
        { "tag_name": "v2.1.10", "html_url": "stable" },
        { "tag_name": "v2.1.9", "html_url": "same" },
    ]);
    assert_eq!(pick_update(&rels, "2.1.9", false).unwrap(), json!({ "version": "2.1.10", "url": "stable" }));
    assert_eq!(pick_update(&rels, "2.1.9", true).unwrap()["url"], "beta");
    assert!(pick_update(&rels, "2.1.10", false).is_none());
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

#[test]
fn trash_moves_file_and_reports_errors() {
    let dir = std::env::temp_dir().join(format!("rl-trash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("a.jar");
    std::fs::write(&f, b"x").unwrap();
    let r = trash_item(f.to_str().unwrap());
    // A headless box may have no trash: then the error shape is what is checked.
    assert!(if r["result"] == true { !f.exists() } else { r["error"].is_string() }, "{r}");
    let r = trash_item(dir.join("missing").to_str().unwrap());
    assert_eq!(r["result"], false);
    assert!(r["error"].is_string());
    let _ = std::fs::remove_dir_all(&dir);
}
