//! Data behind the settings "Mods" tab: which mods are required or optional, their saved
//! toggle states, and writing the toggles back. The HTML stays in `settings.js`.
use serde_json::{json, Map, Value};

type R<T> = Result<T, String>;

const MOD_TYPES: [&str; 4] = ["ForgeMod", "LiteMod", "LiteLoader", "FabricMod"];

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(true, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn versionless(m: &Value) -> R<String> {
    let c = &m["mavenComponents"];
    let s = |k: &str| c.get(k).and_then(Value::as_str);
    Ok(crate::maven::components_to_versionless_identifier(
        s("group").ok_or("TypeError")?,
        s("artifact").ok_or("TypeError")?,
        s("classifier"),
    ))
}

/// Mods of one level as `[{id, name, version, required, enabled, subs}]`, required ones first
/// (the order the UI used). `conf` is the saved `mods` object of this level.
pub fn level(mods: &[Value], conf: &Value) -> R<Vec<Value>> {
    let (mut req, mut opt) = (vec![], vec![]);
    for m in mods {
        if !MOD_TYPES.contains(&m["rawModule"]["type"].as_str().unwrap_or("")) {
            continue;
        }
        let id = versionless(m)?;
        let entry = &conf[&id];
        let required = truthy(&m["required"]["value"]);
        let enabled = required || match entry {
            Value::Object(o) => o.get("value").map_or(false, truthy),
            other => truthy(other),
        };
        let subs = match m["subModules"].as_array() {
            Some(a) if !a.is_empty() => level(a, &entry["mods"])?,
            _ => vec![],
        };
        let fps = m["rawModule"]["categories"].as_array().is_some_and(|c| c.iter().any(|x| x == "optimization"));
        let node = json!({
            "id": id, "name": m["rawModule"]["name"], "version": m["mavenComponents"]["version"],
            "required": required, "enabled": enabled, "fps": fps, "subs": subs,
        });
        if required { req.push(node) } else { opt.push(node) }
    }
    req.extend(opt);
    Ok(req)
}

/// The mod tree of a server of the built distribution model.
pub fn view(model: &Value, server_id: &str, mod_conf: &Value) -> R<Vec<Value>> {
    let server = model["servers"].as_array().and_then(|a| a.iter().find(|s| s["rawServer"]["id"] == server_id)).ok_or("TypeError")?;
    let mut nodes = level(server["modules"].as_array().ok_or("TypeError")?, &mod_conf["mods"])?;
    // required first, then optimization mods (players should keep them on), then the rest; stable
    nodes.sort_by_key(|n| if n["required"] == true { 0 } else if n["fps"] == true { 1 } else { 2 });
    Ok(nodes)
}

/// Copy the UI toggles (`id -> checked`) into a saved `mods` object, submods included. Entries
/// without a toggle keep their value.
pub fn apply(mods: &mut Value, toggles: &Map<String, Value>) {
    let Some(map) = mods.as_object_mut() else { return };
    for (id, entry) in map.iter_mut() {
        let t = toggles.get(id).and_then(Value::as_bool);
        match entry {
            Value::Bool(b) => {
                if let Some(t) = t { *b = t }
            }
            Value::Object(o) => {
                if let Some(t) = t { o.insert("value".into(), json!(t)); }
                if let Some(sub) = o.get_mut("mods") { apply(sub, toggles) }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(group: &str, artifact: &str, required: bool, subs: Value) -> Value {
        json!({"rawModule": {"type": "FabricMod", "name": artifact}, "required": {"value": required},
               "mavenComponents": {"group": group, "artifact": artifact, "version": "1.0", "extension": "jar"}, "subModules": subs})
    }

    #[test]
    fn required_first_and_saved_states() {
        let mods = vec![module("g", "opt", false, json!([])), module("g", "req", true, json!([module("g", "sub", false, json!([]))]))];
        let conf = json!({"g:opt": false, "g:req": {"value": true, "mods": {"g:sub": true}}});
        let v = level(&mods, &conf).unwrap();
        assert_eq!(v[0]["id"], "g:req");
        assert_eq!(v[0]["subs"][0]["enabled"], true);
        assert_eq!(v[1]["enabled"], false);
    }

    fn tagged(artifact: &str, required: bool, cats: Value) -> Value {
        let mut m = module("g", artifact, required, json!([]));
        if !cats.is_null() { m["rawModule"]["categories"] = cats }
        m
    }

    #[test]
    fn fps_flag_follows_optimization_category() {
        let mods = vec![tagged("a", false, json!(["optimization", "utility"])), tagged("b", false, json!(["decoration"])), tagged("c", false, Value::Null)];
        let v = level(&mods, &json!({})).unwrap();
        assert_eq!([&v[0]["fps"], &v[1]["fps"], &v[2]["fps"]], [&json!(true), &json!(false), &json!(false)]);
    }

    #[test]
    fn view_puts_fps_mods_first_among_optional_and_keeps_required_first() {
        let model = json!({"servers": [{"rawServer": {"id": "s"}, "modules": [
            tagged("plain1", false, Value::Null), tagged("fast", false, json!(["optimization"])),
            tagged("req", true, json!(["optimization"])), tagged("plain2", false, Value::Null), tagged("fast2", false, json!(["optimization"]))]}]});
        let ids: Vec<String> = view(&model, "s", &json!({})).unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["g:req", "g:fast", "g:fast2", "g:plain1", "g:plain2"]);
    }

    #[test]
    fn apply_toggles() {
        let mut conf = json!({"g:opt": false, "g:req": {"value": true, "mods": {"g:sub": true}}});
        let t = json!({"g:opt": true, "g:sub": false});
        apply(&mut conf, t.as_object().unwrap());
        assert_eq!(conf, json!({"g:opt": true, "g:req": {"value": true, "mods": {"g:sub": false}}}));
    }
}
