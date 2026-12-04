//! `semver.prerelease` from node-semver (the only semver function the renderer scripts call),
//! checked against the Node original in `tests/semver_golden.rs`.
use crate::config::js_trim;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const MAX_LENGTH: usize = 256;

fn re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let ident = r"(?:0|[1-9]\d*|\d*[a-zA-Z-][a-zA-Z0-9-]*)";
        Regex::new(&format!(
            r"^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-({ident}(?:\.{ident})*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
        ))
        .unwrap()
    })
}

/// `semver.prerelease(version)`: the pre-release identifiers (numbers where numeric), or `null`
/// when there are none or the version is invalid.
pub fn prerelease(version: &str) -> Value {
    let v = js_trim(version);
    if v.len() > MAX_LENGTH {
        return Value::Null;
    }
    let Some(caps) = re().captures(v) else { return Value::Null };
    let too_big = |i: usize| caps[i].parse::<f64>().map_or(true, |n| n > MAX_SAFE_INTEGER);
    if (1..=3).any(too_big) {
        return Value::Null;
    }
    let Some(pre) = caps.get(4) else { return Value::Null };
    Value::Array(
        pre.as_str()
            .split('.')
            .map(|id| match id.parse::<f64>() {
                Ok(n) if id.bytes().all(|b| b.is_ascii_digit()) && n < MAX_SAFE_INTEGER => json!(n as u64),
                _ => json!(id),
            })
            .collect(),
    )
}
