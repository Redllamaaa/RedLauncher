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

#[test]
fn matches_node_semver_satisfies() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/satisfies_golden.json")).unwrap();
    for c in &cases {
        let (v, r) = (c["v"].as_str().unwrap(), c["r"].as_str().unwrap());
        assert_eq!(redlauncher_lib::semverutil::satisfies(v, r), c["s"].as_bool().unwrap(), "satisfies({v:?}, {r:?})");
    }
}
