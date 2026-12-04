//! Port of helios-core's `MavenUtil` (`common/util/MavenUtil.js`). Checked against the Node
//! original in `tests/distro_golden.rs`. A JSON `null` argument stands for JS `undefined`.
//! `mavenIdentifierToUrl` / `mavenComponentsToUrl` are not ported: they build `new URL()` from a
//! relative path, which always throws, and nothing in the launcher calls them.
use crate::config::path_join;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;

type R<T> = Result<T, String>;

fn re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // Unanchored on purpose, exactly like the original.
    R.get_or_init(|| Regex::new(r"([^@:]+):([^@:]+):?([^@:]+)?:?(?:([^@:]+))?:?(?:@{1}([^@:]+))?").unwrap())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Components {
    pub group: String,
    pub artifact: String,
    pub version: Option<String>,
    pub classifier: Option<String>,
    pub extension: String,
}

impl Components {
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("group".into(), json!(self.group));
        m.insert("artifact".into(), json!(self.artifact));
        if let Some(v) = &self.version {
            m.insert("version".into(), json!(v));
        }
        if let Some(c) = &self.classifier {
            m.insert("classifier".into(), json!(c));
        }
        m.insert("extension".into(), json!(self.extension));
        Value::Object(m)
    }
}

pub fn is_maven_identifier(id: &str) -> bool {
    re().is_match(id)
}

pub fn get_maven_components(id: &str, extension: &str) -> R<Components> {
    let caps = re().captures(id).ok_or("Id is not a maven identifier.")?;
    let g = |i: usize| caps.get(i).map(|m| m.as_str().to_string());
    Ok(Components {
        group: g(1).unwrap(),
        artifact: g(2).unwrap(),
        version: g(3),
        classifier: g(4),
        extension: g(5).unwrap_or_else(|| extension.to_string()),
    })
}

/// JS template literal of a possibly-undefined string.
fn s(v: Option<&str>) -> &str {
    v.unwrap_or("undefined")
}

pub fn components_to_identifier(group: &str, artifact: &str, version: Option<&str>, classifier: Option<&str>, extension: Option<&str>) -> String {
    format!(
        "{group}:{artifact}:{}{}{}",
        s(version),
        classifier.map(|c| format!(":{c}")).unwrap_or_default(),
        extension.map(|e| format!("@{e}")).unwrap_or_default()
    )
}

pub fn components_to_extensionless_identifier(group: &str, artifact: &str, version: Option<&str>, classifier: Option<&str>) -> String {
    components_to_identifier(group, artifact, version, classifier, None)
}

pub fn components_to_versionless_identifier(group: &str, artifact: &str, classifier: Option<&str>) -> String {
    // `classifier ? ...`: an empty string is falsy here, unlike the `!= null` checks elsewhere.
    format!("{group}:{artifact}{}", classifier.filter(|c| !c.is_empty()).map(|c| format!(":{c}")).unwrap_or_default())
}

pub fn components_as_path(group: &str, artifact: &str, version: Option<&str>, classifier: Option<&str>, extension: &str) -> String {
    let v = s(version);
    format!(
        "{}/{artifact}/{v}/{artifact}-{v}{}.{extension}",
        group.replace('.', "/"),
        classifier.map(|c| format!("-{c}")).unwrap_or_default()
    )
}

pub fn identifier_as_path(id: &str, extension: &str) -> R<String> {
    let c = get_maven_components(id, extension)?;
    Ok(components_as_path(&c.group, &c.artifact, c.version.as_deref(), c.classifier.as_deref(), &c.extension))
}

/// `path.normalize` on POSIX.
pub fn normalize(p: &str) -> String {
    path_join("", p)
}

pub fn identifier_to_path(id: &str, extension: &str) -> R<String> {
    identifier_as_path(id, extension).map(|p| normalize(&p))
}

pub fn components_as_normalized_path(group: &str, artifact: &str, version: Option<&str>, classifier: Option<&str>, extension: &str) -> String {
    normalize(&components_as_path(group, artifact, version, classifier, extension))
}

/// Dispatch by the JS method name with the JS positional arguments.
pub fn call(op: &str, a: &[Value]) -> R<Option<Value>> {
    let st = |i: usize| a.get(i).and_then(Value::as_str);
    let need = |i: usize| st(i).ok_or_else(|| "TypeError".to_string());
    let ext = |i: usize| st(i).unwrap_or("jar");
    Ok(Some(match op {
        "isMavenIdentifier" => json!(is_maven_identifier(need(0)?)),
        "getMavenComponents" => get_maven_components(need(0)?, ext(1))?.to_json(),
        "mavenIdentifierAsPath" => json!(identifier_as_path(need(0)?, ext(1))?),
        "mavenIdentifierToPath" => json!(identifier_to_path(need(0)?, ext(1))?),
        "mavenComponentsToIdentifier" => json!(components_to_identifier(need(0)?, need(1)?, st(2), st(3), st(4))),
        "mavenComponentsToExtensionlessIdentifier" => json!(components_to_extensionless_identifier(need(0)?, need(1)?, st(2), st(3))),
        "mavenComponentsToVersionlessIdentifier" => json!(components_to_versionless_identifier(need(0)?, need(1)?, st(2))),
        "mavenComponentsAsPath" => json!(components_as_path(need(0)?, need(1)?, st(2), st(3), ext(4))),
        "mavenComponentsAsNormalizedPath" => json!(components_as_normalized_path(need(0)?, need(1)?, st(2), st(3), ext(4))),
        other => return Err(format!("unknown maven op {other}")),
    }))
}
