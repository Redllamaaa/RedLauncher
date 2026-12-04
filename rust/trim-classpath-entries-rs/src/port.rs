//! The Rust port of `app/assets/js/launcherutil/index.js`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `trimClasspathEntries` (`app/assets/js/launcherutil/index.js:4`).
pub fn trim_classpath_entries(list: serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    let items = match list {
        Value::Array(items) => items,
        _ => return Err("TypeError: list.map is not a function".to_string()),
    };
    let mut out = Vec::with_capacity(items.len());
    for entry in items {
        match &entry {
            Value::String(s) => match s.find(".jar") {
                // JS compares UTF-16 offsets; here "match ends the string" is the same test.
                Some(i) if i + 4 != s.len() => out.push(Value::String(s[..i + 4].to_string())),
                _ => out.push(entry),
            },
            Value::Null => {
                return Err(
                    "TypeError: Cannot read properties of null (reading 'indexOf')".to_string(),
                );
            }
            _ => return Err("TypeError: entry.indexOf is not a function".to_string()),
        }
    }
    Ok(Value::Array(out))
}
