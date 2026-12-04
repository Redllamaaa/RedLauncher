use redlauncher_lib::dropin;
use serde_json::Value;
use std::fs;
use std::path::Path;

const ROOT: &str = "/tmp/rl_dropin";

fn sub(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(s.replace("$ROOT", ROOT)),
        Value::Array(a) => Value::Array(a.iter().map(sub).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), sub(x))).collect()),
        o => o.clone(),
    }
}
fn unsub(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(s.replace(ROOT, "$ROOT")),
        Value::Array(a) => Value::Array(a.iter().map(unsub).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), unsub(x))).collect()),
        o => o.clone(),
    }
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, Option<String>)>) {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    for n in names {
        let full = dir.join(&n);
        let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
        if full.is_dir() {
            out.push((format!("{r}/"), None));
            walk(&full, &r, out);
        } else {
            out.push((r, Some(fs::read_to_string(&full).unwrap())));
        }
    }
}

#[test]
fn matches_node_dropinmodutil() {
    let g: Value = serde_json::from_str(include_str!("fixtures/dropin_golden.json")).unwrap();
    let _ = fs::remove_dir_all(ROOT);
    for e in g["tree"].as_array().unwrap() {
        let (p, c) = (e[0].as_str().unwrap(), &e[1]);
        let full = Path::new(ROOT).join(p);
        match c.as_str() {
            None => fs::create_dir_all(&full).unwrap(),
            Some(c) => {
                fs::create_dir_all(full.parent().unwrap()).unwrap();
                fs::write(&full, c).unwrap();
            }
        }
    }
    for (i, op) in g["ops"].as_array().unwrap().iter().enumerate() {
        let name = op["op"].as_str().unwrap();
        let args: Vec<Value> = op["args"].as_array().unwrap().iter().map(sub).collect();
        let got = dropin::call(name, &args);
        let want = &op["res"];
        let ctx = format!("op#{i} {name}({})", op["args"]);
        if want.get("throws").is_some() {
            assert!(got.is_err(), "{ctx}: expected a throw, got {got:?}");
        } else if want.get("undef").is_some() {
            assert_eq!(got, Ok(None), "{ctx}");
        } else {
            assert_eq!(got.as_ref().map(|v| v.as_ref().map(unsub)), Ok(Some(want["v"].clone())), "{ctx}");
        }
    }
    let mut final_tree = Vec::new();
    walk(Path::new(ROOT), "", &mut final_tree);
    let want: Vec<(String, Option<String>)> = g["final"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e[0].as_str().unwrap().to_string(), e[1].as_str().map(String::from)))
        .collect();
    assert_eq!(final_tree, want, "final directory tree");
}

#[test]
fn delete_reports_failure_for_missing_file() {
    let r = dropin::delete_dropin_mod("/tmp/rl_dropin/definitely-missing", "x.jar");
    assert_eq!(r["result"], false);
}
