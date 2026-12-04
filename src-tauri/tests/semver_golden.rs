use redlauncher_lib::semverutil::prerelease;
use serde_json::Value;

#[test]
fn matches_node_semver_prerelease() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/semver_golden.json")).unwrap();
    for c in &cases {
        let v = c["v"].as_str().unwrap();
        assert_eq!(prerelease(v), c["r"], "prerelease({v:?})");
    }
    assert!(cases.len() > 40);
}
