use redlauncher_lib::lang::Lang;
use serde_json::Value;
use std::collections::HashMap;

#[test]
fn matches_node_langloader() {
    let lang = Lang::setup().unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/lang_golden.json")).unwrap();
    let mut checked = 0;
    for c in &cases {
        let id = c["id"].as_str().unwrap();
        let ph: Option<HashMap<String, String>> = c["ph"].as_object().map(|m| {
            m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
        });
        let got = lang.query(id, ph.as_ref());
        let out = &c["out"];
        if let Some(s) = out.get("s") {
            assert_eq!(got.as_ref().unwrap().as_deref(), s.as_str(), "id={id} ph={:?}", c["ph"]);
        } else if out.get("undef").is_some() {
            assert_eq!(got, Ok(None), "id={id}");
        } else if out.get("throws").is_some() {
            assert!(got.is_err(), "id={id} should throw");
        } else {
            continue; // table result: not supported, see Lang::query
        }
        checked += 1;
    }
    assert!(checked >= 560, "only {checked} cases checked");
}
