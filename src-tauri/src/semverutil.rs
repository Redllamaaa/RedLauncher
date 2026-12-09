//! The two node-semver calls the launcher makes (`prerelease` for the renderer, `satisfies` for Java
//! ranges), on the `semver` crate. ponytail: no hyphen ranges or `>= 17` with a space; add if a
//! distribution ever needs them.
use semver::{Version, VersionReq};
use serde_json::{json, Value};

pub fn prerelease(version: &str) -> Value {
    let Ok(v) = Version::parse(version.trim().trim_start_matches('v')) else { return Value::Null };
    if v.pre.is_empty() {
        return Value::Null;
    }
    Value::Array(v.pre.as_str().split('.').map(|id| id.parse::<u64>().map_or(json!(id), |n| json!(n))).collect())
}

/// npm-style range (`||`, space-separated comparators, `x` wildcards) against a release version.
pub fn satisfies(version: &str, range: &str) -> bool {
    let Ok(v) = Version::parse(version.trim()) else { return false };
    range.split("||").any(|set| {
        let req = set.split_whitespace().collect::<Vec<_>>().join(",").replace(['x', 'X'], "*");
        VersionReq::parse(&req).is_ok_and(|r| r.matches(&v))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_prerelease() {
        assert!(satisfies("21.0.2", ">=21.x") && satisfies("17.0.9", ">=17.x") && satisfies("8.0.392", "8.x"));
        assert!(!satisfies("17.0.9", ">=21.x") && !satisfies("11.0.1", "8.x") && satisfies("11.0.1", "8.x || 11.x"));
        assert_eq!(prerelease("1.2.3-beta.2"), json!(["beta", 2]));
        assert_eq!(prerelease("1.2.3"), Value::Null);
    }
}
