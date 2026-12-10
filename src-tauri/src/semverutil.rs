//! node-semver `satisfies` for Java ranges, on the `semver` crate. ponytail: no hyphen ranges or `>= 17` with a space; add if a
//! distribution ever needs them.
use semver::{Version, VersionReq};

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
    }
}
