//! Port of helios-core's `MojangUtils` (`common/util/MojangUtils.js`). The JS reads
//! `process.platform`; here the platform (Node naming: darwin, win32, linux) is a parameter.
//! Checked against the Node original in `tests/distro_golden.rs`.
use crate::config::js_parse_int;
use serde_json::Value;

type R<T> = Result<T, String>;

pub fn get_mojang_os(platform: &str) -> &str {
    match platform {
        "darwin" => "osx",
        "win32" => "windows",
        other => other, // "linux" and anything unknown map to themselves
    }
}

pub fn validate_library_rules(rules: &Value, platform: &str) -> R<bool> {
    let list = match rules {
        Value::Null => return Ok(false),
        Value::Array(a) => a,
        _ => return Err("TypeError: rules is not iterable".into()),
    };
    let os_moj = get_mojang_os(platform);
    for rule in list {
        let Value::Object(r) = rule else {
            return Err("TypeError: rule is null".into());
        };
        let (action, os) = (r.get("action"), r.get("os"));
        if action.map_or(false, |a| !a.is_null()) && os.map_or(false, |o| !o.is_null()) {
            let os_name = os.and_then(|o| o.get("name")).and_then(Value::as_str);
            match action.and_then(Value::as_str) {
                Some("allow") => return Ok(os_name == Some(os_moj)),
                Some("disallow") => return Ok(os_name != Some(os_moj)),
                _ => {}
            }
        }
    }
    Ok(true)
}

pub fn validate_library_natives(natives: &Value, platform: &str) -> bool {
    match natives {
        Value::Null => true,
        Value::Object(m) => m.contains_key(get_mojang_os(platform)),
        _ => false,
    }
}

pub fn is_library_compatible(rules: &Value, natives: &Value, platform: &str) -> R<bool> {
    if rules.is_null() {
        Ok(validate_library_natives(natives, platform))
    } else {
        validate_library_rules(rules, platform)
    }
}

/// True if `actual` is greater than or equal to `desired` (JS `parseInt` on each dotted part).
pub fn mc_version_at_least(desired: &str, actual: &str) -> bool {
    let des: Vec<&str> = desired.split('.').collect();
    let mut act: Vec<&str> = actual.split('.').collect();
    while act.len() < des.len() {
        act.push("0");
    }
    for i in 0..des.len() {
        let pd = js_parse_int(&Value::String(des[i].into()));
        let pa = js_parse_int(&Value::String(act[i].into()));
        if let (Some(pa), Some(pd)) = (pa, pd) {
            if pa > pd {
                return true;
            } else if pa < pd {
                return false;
            }
        } // NaN compares false both ways: carry on
    }
    true
}

pub fn call(op: &str, platform: &str, a: &[Value]) -> R<Option<Value>> {
    let s = |i: usize| a.get(i).and_then(Value::as_str).ok_or_else(|| "TypeError".to_string());
    let null = Value::Null;
    let arg = |i: usize| a.get(i).unwrap_or(&null);
    Ok(Some(match op {
        "getMojangOS" => get_mojang_os(platform).into(),
        "validateLibraryRules" => validate_library_rules(arg(0), platform)?.into(),
        "validateLibraryNatives" => validate_library_natives(arg(0), platform).into(),
        "isLibraryCompatible" => is_library_compatible(arg(0), arg(1), platform)?.into(),
        "mcVersionAtLeast" => mc_version_at_least(s(0)?, s(1)?).into(),
        other => return Err(format!("unknown mojang op {other}")),
    }))
}
