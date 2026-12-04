//! Port of `app/assets/js/langloader.js`. Checked against Node-recorded cases in
//! `tests/fixtures/lang_golden.json` (see `tests/lang_golden.rs`).
use serde_json::Value;
use std::collections::HashMap;

const EN_US: &str = include_str!("../../app/assets/lang/en_US.toml");
const CUSTOM: &str = include_str!("../../app/assets/lang/_custom.toml");

#[derive(Debug, PartialEq)]
pub enum LangError {
    /// JS threw a TypeError (reading a key of `undefined`, or `.replace` on `undefined`).
    TypeError,
    Parse(String),
}

#[derive(Default)]
pub struct Lang {
    tree: Value,
}

/// lodash.merge: plain objects merge recursively, arrays merge by index, anything else overwrites.
fn merge(dst: &mut Value, src: Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                match d.get_mut(&k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        d.insert(k, v);
                    }
                }
            }
        }
        (Value::Array(d), Value::Array(s)) => {
            for (i, v) in s.into_iter().enumerate() {
                if i < d.len() {
                    merge(&mut d[i], v);
                } else {
                    d.push(v);
                }
            }
        }
        (d, s) => *d = s,
    }
}

/// JS `String.prototype.replace(string, string)`: first match only, and `$$`, `$&`,
/// `` $` ``, `$'` in the replacement are special (`$n` stays literal with a string pattern).
fn js_replace_first(text: &str, pat: &str, rep: &str) -> String {
    let Some(i) = text.find(pat) else {
        return text.to_string();
    };
    let (before, after) = (&text[..i], &text[i + pat.len()..]);
    let mut out = String::from(before);
    let mut chars = rep.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' {
            match chars.peek() {
                Some('$') => {
                    chars.next();
                    out.push('$');
                }
                Some('&') => {
                    chars.next();
                    out.push_str(pat);
                }
                Some('`') => {
                    chars.next();
                    out.push_str(before);
                }
                Some('\'') => {
                    chars.next();
                    out.push_str(after);
                }
                _ => out.push('$'),
            }
        } else {
            out.push(c);
        }
    }
    out.push_str(after);
    out
}

impl Lang {
    pub fn load_toml(&mut self, src: &str) -> Result<(), LangError> {
        let parsed: Value = toml::from_str(src).map_err(|e| LangError::Parse(e.to_string()))?;
        if self.tree.is_null() {
            self.tree = Value::Object(Default::default());
        }
        merge(&mut self.tree, parsed);
        Ok(())
    }

    /// `setupLanguage`: en_US, then the launcher customizer's `_custom` overrides.
    pub fn setup() -> Result<Self, LangError> {
        let mut l = Self::default();
        l.load_toml(EN_US)?;
        l.load_toml(CUSTOM)?;
        Ok(l)
    }

    /// `query`: `Ok(None)` is JS `undefined`. A table result (JS returns the object) is not
    /// supported and reported as `None`; the launcher only queries string leaves.
    pub fn query(
        &self,
        id: &str,
        placeholders: Option<&HashMap<String, String>>,
    ) -> Result<Option<String>, LangError> {
        let mut res: Option<&Value> = Some(&self.tree);
        for key in id.split('.') {
            res = match res {
                None => return Err(LangError::TypeError), // undefined[key]
                Some(Value::Object(m)) => m.get(key),
                Some(_) => None, // property of a string/number is undefined
            };
        }
        let mut text = match res {
            Some(Value::String(s)) => Some(s.clone()),
            _ => None,
        };
        if let Some(ph) = placeholders {
            // JS iterates `Object.entries`: insertion order. `HashMap` loses it, so callers
            // that care about order must pass keys that do not overlap.
            for (k, v) in ph {
                let Some(t) = text.as_ref() else {
                    return Err(LangError::TypeError); // undefined.replace
                };
                text = Some(js_replace_first(t, &format!("{{{k}}}"), v));
            }
        }
        Ok(text)
    }

    pub fn query_js(&self, id: &str, ph: Option<&HashMap<String, String>>) -> Result<Option<String>, LangError> {
        self.query(&format!("js.{id}"), ph)
    }

    pub fn query_ejs(&self, id: &str, ph: Option<&HashMap<String, String>>) -> Result<Option<String>, LangError> {
        self.query(&format!("ejs.{id}"), ph)
    }
}
