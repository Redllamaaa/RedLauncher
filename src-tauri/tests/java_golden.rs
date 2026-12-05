use redlauncher_lib::java::*;
use serde_json::{json, Value};

fn env() -> Env {
    Env { platform: "linux".into(), arch: "x64".into() }
}

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/java_golden.json")).unwrap()
}

#[test]
fn matches_node_validate_selected_jvm() {
    for c in golden()["validate"].as_array().unwrap() {
        let (p, r) = (c["path"].as_str().unwrap(), c["range"].as_str().unwrap());
        let got = match validate_selected_jvm(&env(), p, r) {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "err": e.split(':').next().unwrap() }),
        };
        assert_eq!(got, c["res"], "validateSelectedJvm({p:?}, {r:?})");
    }
}

#[test]
fn matches_node_rank() {
    for c in golden()["rank"].as_array().unwrap() {
        let items: Vec<([f64; 3], String)> = c["in"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| ([x[0].as_f64().unwrap(), x[1].as_f64().unwrap(), x[2].as_f64().unwrap()], x[3].as_str().unwrap().to_string()))
            .collect();
        assert_eq!(json!(rank_paths(&items)), c["out"], "rank {:?}", c["in"]);
    }
}

#[test]
fn matches_node_path_helpers_and_version_parse() {
    let g = golden();
    for c in g["pure"].as_array().unwrap() {
        let p = c["p"].as_str().unwrap();
        assert_eq!(ensure_java_dir_is_root(&env(), p), c["root"].as_str().unwrap(), "ensure {p:?}");
        assert_eq!(java_exec_from_root(&env(), p), c["exec"].as_str().unwrap(), "exec {p:?}");
        assert_eq!(is_java_exec_path(&env(), p), c["isExec"].as_bool().unwrap(), "isExec {p:?}");
    }
    for c in g["ver"].as_array().unwrap() {
        let v = c["v"].as_str().unwrap();
        let want = if c.get("err").is_some() { json!(null) } else { c["r"].clone() };
        let got = parse_java_runtime_version(v).map_or(json!(null), |a| json!({ "major": redlauncher_lib::config::num(a[0]), "minor": redlauncher_lib::config::num(a[1]), "patch": redlauncher_lib::config::num(a[2]) }));
        assert_eq!(got, want, "parse {v:?}");
    }
}
