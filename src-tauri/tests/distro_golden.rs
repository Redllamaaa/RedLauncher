use redlauncher_lib::{distribution, maven, mojangutils};
use serde_json::Value;

/// Compare a Rust result with a recorded Node result: same value, or both threw (and for plain
/// `Error`s, the same message).
fn check(ctx: &str, got: Result<Option<Value>, String>, want: &Value) {
    if want.get("throws").is_some() {
        let err = got.as_ref().expect_err(&format!("{ctx}: expected a throw, got {got:?}"));
        if want["name"] == "Error" {
            assert_eq!(err, want["message"].as_str().unwrap(), "{ctx}: error message");
        }
    } else if want.get("undef").is_some() {
        assert_eq!(got, Ok(None), "{ctx}");
    } else {
        assert_eq!(got.as_ref().map(|v| v.as_ref()), Ok(Some(&want["v"])), "{ctx}");
    }
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/distro_golden.json")).unwrap()
}

#[test]
fn matches_node_mavenutil() {
    let g = golden();
    let ops = g["maven"].as_array().unwrap();
    for (i, c) in ops.iter().enumerate() {
        let args = c["args"].as_array().unwrap();
        check(&format!("maven#{i} {}({args:?})", c["op"]), maven::call(c["op"].as_str().unwrap(), args), &c["res"]);
    }
    assert!(ops.len() > 300);
}

#[test]
fn matches_node_mojangutils() {
    let g = golden();
    let ops = g["mojang"].as_array().unwrap();
    for (i, c) in ops.iter().enumerate() {
        let platform = c["platform"].as_str().unwrap_or("linux");
        let args = c["args"].as_array().unwrap();
        check(&format!("mojang#{i} {} on {platform} ({args:?})", c["op"]), mojangutils::call(c["op"].as_str().unwrap(), platform, args), &c["res"]);
    }
    assert!(ops.len() > 250);
}

#[test]
fn matches_node_distribution_model() {
    let g = golden();
    let cases = g["distro"].as_array().unwrap();
    for c in cases {
        let got = distribution::build(
            c["raw"].clone(),
            c["common"].as_str().unwrap(),
            c["instance"].as_str().unwrap(),
            c["platform"].as_str().unwrap(),
            c["arch"].as_str().unwrap(),
        );
        check(&format!("distro {}", c["name"]), got.map(Some), &c["res"]);
    }
    assert!(cases.len() > 70);
}
