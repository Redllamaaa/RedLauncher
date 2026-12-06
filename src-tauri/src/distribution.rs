//! Port of helios-core's `HeliosDistribution` / `HeliosServer` / `HeliosModule`
//! (`common/distribution/DistributionFactory.js`). Checked against the Node original in
//! `tests/distro_golden.rs` (the real `distribution.json` on four platforms plus 70 edge cases).
//!
//! The result is the JSON a `JSON.stringify` of the JS object would give: the (possibly mutated)
//! raw distribution, the main server index, and per server / module the derived fields. The
//! JS methods (`getPath()`, `getMavenIdentifier()`, ...) are lookups on those fields.
//! `process.platform` / `process.arch` are parameters (Node naming: darwin/linux/win32, x64/arm64).
use crate::config::{js_number, js_to_string, num, path_join_all};
use crate::maven;
use crate::mojangutils::mc_version_at_least;
use serde_json::{json, Map, Value};

type R<T> = Result<T, String>;
const TYPE_ERROR: &str = "TypeError";

fn type_error<T>() -> R<T> {
    Err(TYPE_ERROR.into())
}

/// JS truthiness of a JSON value (`undefined` is `None`).
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map_or(true, |f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `${value}`.
fn js_str(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Object(_)) => "[object Object]".into(),
        Some(Value::Array(a)) => a.iter().map(|x| if x.is_null() { String::new() } else { js_str(Some(x)) }).collect::<Vec<_>>().join(","),
        Some(other) => js_to_string(other),
    }
}

/// `value ?? fallback` for a present-or-missing property.
fn non_null(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}

pub fn build(raw: Value, common_dir: &str, instance_dir: &str, platform: &str, arch: &str) -> R<Value> {
    let mut raw = raw;
    // constructor: `rawDistribution.servers.map(...)` throws if `servers` is not an array
    let main_server_index = resolve_main_server_index(&mut raw)?;
    let servers = match raw.get("servers") {
        Some(Value::Array(a)) => a.clone(),
        _ => return type_error(),
    };
    let built = servers
        .iter()
        .map(|s| build_server(s, common_dir, instance_dir, platform, arch))
        .collect::<R<Vec<_>>>()?;
    Ok(json!({ "rawDistribution": raw, "mainServerIndex": main_server_index, "servers": built }))
}

fn resolve_main_server_index(raw: &mut Value) -> R<usize> {
    let servers = match raw.get_mut("servers") {
        Some(Value::Array(a)) => a,
        _ => return type_error(),
    };
    if servers.is_empty() {
        eprintln!("Distribution has 0 configured servers. This doesnt seem right..");
        return Ok(0);
    }
    let mut index: Option<usize> = None;
    for i in 0..servers.len() {
        let Value::Object(s) = &mut servers[i] else {
            return type_error(); // null.mainServer
        };
        if index.is_none() {
            if truthy(s.get("mainServer")) {
                index = Some(i);
            }
        } else {
            s.insert("mainServer".into(), Value::Bool(false));
        }
    }
    Ok(match index {
        Some(i) => i,
        None => {
            if let Value::Object(s) = &mut servers[0] {
                s.insert("mainServer".into(), Value::Bool(true));
            }
            0
        }
    })
}

fn build_server(raw: &Value, common_dir: &str, instance_dir: &str, platform: &str, arch: &str) -> R<Value> {
    let (hostname, port) = parse_address(raw)?;
    let java = effective_java_options(raw, platform, arch)?;
    let modules = match raw.get("modules") {
        Some(Value::Array(a)) => a,
        _ => return type_error(),
    };
    let server_id = raw.get("id");
    let mods = modules
        .iter()
        .map(|m| build_module(m, server_id, common_dir, instance_dir))
        .collect::<R<Vec<_>>>()?;
    Ok(json!({ "rawServer": raw, "modules": mods, "hostname": hostname, "port": port, "effectiveJavaOptions": java }))
}

fn parse_address(raw: &Value) -> R<(String, Value)> {
    let Some(Value::String(addr)) = raw.get("address") else {
        return type_error(); // undefined.includes
    };
    if addr.contains(':') {
        let pieces: Vec<&str> = addr.split(':').collect();
        let port = js_number(pieces[1]).filter(|p| p.is_finite() && p.fract() == 0.0);
        match port {
            Some(p) => Ok((pieces[0].to_string(), num(p + 0.0))),
            None => Err(format!("Malformed server address for {}. Port must be an integer!", js_str(raw.get("id")))),
        }
    } else {
        Ok((addr.clone(), json!(25565)))
    }
}

fn effective_java_options(raw: &Value, platform: &str, arch: &str) -> R<Value> {
    let jo = raw.get("javaOptions").filter(|v| !v.is_null());
    // `javaOptions?.platformOptions ?? []`, then `for (const option of options)`
    let options: Vec<&Value> = match jo.and_then(|j| non_null(j.get("platformOptions"))) {
        None => vec![],
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::String(_)) => vec![], // iterates characters: none has a `.platform`
        Some(_) => return type_error(),
    };
    // slot 0: platform and arch match, slot 1: platform only, slot 3: the base options
    let mut slots: [Option<&Value>; 4] = [None; 4];
    for option in options {
        if option.is_null() {
            return type_error();
        }
        if option.get("platform").and_then(Value::as_str) == Some(platform) {
            if option.get("architecture").and_then(Value::as_str) == Some(arch) {
                slots[0] = Some(option);
            } else {
                slots[1] = Some(option);
            }
        }
    }
    let base = jo.cloned().unwrap_or(Value::Null);
    // The loop in the original runs 3..0 and each present slot overwrites all three fields, so the
    // lowest present slot wins as a whole (even its undefined fields).
    let chosen: &Value = slots[0].or(slots[1]).unwrap_or(&base);
    let (default_range, default_major) = default_java_version(raw)?;
    Ok(json!({
        "supported": non_null(chosen.get("supported")).cloned().unwrap_or(json!(default_range)),
        "distribution": non_null(chosen.get("distribution")).cloned().unwrap_or(json!(if platform == "darwin" { "CORRETTO" } else { "TEMURIN" })),
        "suggestedMajor": non_null(chosen.get("suggestedMajor")).cloned().unwrap_or(json!(default_major)),
    }))
}

fn default_java_version(raw: &Value) -> R<(&'static str, u32)> {
    let Some(Value::String(v)) = raw.get("minecraftVersion") else {
        return type_error(); // undefined.split
    };
    Ok(if mc_version_at_least("1.20.5", v) {
        (">=21.x", 21)
    } else if mc_version_at_least("1.17", v) {
        (">=17.x", 17)
    } else {
        ("8.x", 8)
    })
}

fn build_module(raw: &Value, server_id: Option<&Value>, common_dir: &str, instance_dir: &str) -> R<Value> {
    if !raw.is_object() {
        return type_error();
    }
    let ty = raw.get("type").and_then(Value::as_str).unwrap_or("");
    let artifact = raw.get("artifact").filter(|a| a.is_object());
    // artifact?.path ?? ... : reading `artifact.path` with no artifact throws
    let artifact_path = |need: bool| -> R<Option<Value>> {
        match artifact {
            Some(a) => Ok(non_null(a.get("path")).cloned()),
            None if need => type_error(),
            None => Ok(None),
        }
    };

    // resolveMavenComponents
    let id = js_str(raw.get("id"));
    let components = if ty == "File" && artifact_path(true)?.is_some() {
        None
    } else if ty == "VersionManifest" {
        None
    } else {
        let (name, ty_s) = (js_str(raw.get("name")), js_str(raw.get("type")));
        if !maven::is_maven_identifier(&id) {
            return Err(if ty != "File" {
                format!("Module {name} ({id}) of type {ty_s} must have a valid maven identifier!")
            } else {
                format!("Module {name} ({id}) of type {ty_s} must either declare an artifact path or have a valid maven identifier!")
            });
        }
        Some(maven::get_maven_components(&id, "jar").map_err(|e| format!("Failed to resolve maven components for module {name} ({id}) of type {ty_s}. Reason: {e}"))?)
    };

    // resolveRequired
    let required = match non_null(raw.get("required")) {
        None => json!({ "value": true, "def": true }),
        Some(r) => json!({
            "value": non_null(r.get("value")).cloned().unwrap_or(json!(true)),
            "def": non_null(r.get("def")).cloned().unwrap_or(json!(true)),
        }),
    };

    // resolveLocalPath
    let sid = js_str(server_id);
    let local_path = if ty == "VersionManifest" {
        path_join_all(&[common_dir, "versions", &id, &format!("{id}.json")])
    } else {
        let relative = match artifact_path(true)? {
            Some(Value::String(p)) => p,
            Some(_) => return type_error(),
            None => {
                let c = components.as_ref().ok_or(TYPE_ERROR)?;
                maven::components_as_normalized_path(&c.group, &c.artifact, c.version.as_deref(), c.classifier.as_deref(), &c.extension)
            }
        };
        match ty {
            "Library" | "Forge" | "ForgeHosted" | "Fabric" | "LiteLoader" => path_join_all(&[common_dir, "libraries", &relative]),
            "ForgeMod" | "LiteMod" => path_join_all(&[common_dir, "modstore", &relative]),
            "FabricMod" => path_join_all(&[common_dir, "mods", "fabric", &relative]),
            _ => path_join_all(&[instance_dir, &sid, &relative]),
        }
    };

    let sub_modules = match non_null(raw.get("subModules")) {
        Some(Value::Array(a)) => a.iter().map(|m| build_module(m, server_id, common_dir, instance_dir)).collect::<R<Vec<_>>>()?,
        Some(_) => return type_error(),
        None => vec![],
    };

    let mut m = Map::new();
    m.insert("rawModule".into(), raw.clone());
    m.insert("serverId".into(), server_id.cloned().unwrap_or(Value::Null));
    m.insert("subModules".into(), Value::Array(sub_modules));
    m.insert("mavenComponents".into(), components.map_or(Value::Null, |c| c.to_json()));
    m.insert("required".into(), required);
    m.insert("localPath".into(), json!(local_path));
    Ok(Value::Object(m))
}
