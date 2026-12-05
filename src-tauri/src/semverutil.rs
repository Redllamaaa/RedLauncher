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

// ---------- satisfies ----------
// node-semver's range grammar for release versions: `||`, hyphen ranges, `^`, `~`, x-ranges and
// the comparison operators. Pre-release tags in a range are not supported (a range containing one
// never matches); Java versions never carry them.

type V = (f64, f64, f64);

fn cmp(a: V, b: V) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

const X: &str = r"(?:0|[1-9][0-9]*|[xX*])";

fn partial_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(&format!(r"^({X})(?:\.({X})(?:\.({X}))?)?$")).unwrap())
}

/// `[major, minor, patch]` as numbers, `None` for an x/missing part.
fn partial(s: &str) -> Option<[Option<f64>; 3]> {
    let c = partial_re().captures(s)?;
    let part = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<f64>().ok());
    Some([part(1), part(2), part(3)])
}

/// One comparator: operator and version; `None` is "any".
type Comp = Option<(&'static str, V)>;

fn xrange(op: &str, p: [Option<f64>; 3]) -> Option<Vec<Comp>> {
    let [m, n, pa] = p;
    let any_x = pa.is_none();
    let mut op = if op == "=" && any_x { "" } else { op };
    let Some(mj) = m else {
        return Some(if op == ">" || op == "<" { vec![Some(("<", (0.0, 0.0, 0.0)))] } else { vec![None] });
    };
    if !op.is_empty() && any_x {
        let xm = n.is_none();
        let (mut a, mut b, mut c) = (mj, n.unwrap_or(0.0), 0.0);
        let _ = &mut c;
        match op {
            ">" => {
                op = ">=";
                if xm {
                    a += 1.0;
                    b = 0.0;
                } else {
                    b += 1.0;
                }
            }
            "<=" => {
                op = "<";
                if xm {
                    a += 1.0;
                } else {
                    b += 1.0;
                }
            }
            _ => {}
        }
        return Some(vec![Some((leak(op), (a, b, c)))]);
    }
    Some(match (n, pa) {
        (None, _) => vec![Some((">=", (mj, 0.0, 0.0))), Some(("<", (mj + 1.0, 0.0, 0.0)))],
        (Some(n), None) => vec![Some((">=", (mj, n, 0.0))), Some(("<", (mj, n + 1.0, 0.0)))],
        (Some(n), Some(p)) => vec![Some((if op.is_empty() { "=" } else { leak(op) }, (mj, n, p)))],
    })
}

fn leak(op: &str) -> &'static str {
    ["<", "<=", ">", ">=", "="].into_iter().find(|o| *o == op).unwrap_or("=")
}

fn caret(p: [Option<f64>; 3]) -> Vec<Comp> {
    let [m, n, pa] = p;
    let Some(mj) = m else { return vec![None] };
    match (n, pa) {
        (None, _) => vec![Some((">=", (mj, 0.0, 0.0))), Some(("<", (mj + 1.0, 0.0, 0.0)))],
        (Some(n), None) if mj == 0.0 => vec![Some((">=", (0.0, n, 0.0))), Some(("<", (0.0, n + 1.0, 0.0)))],
        (Some(n), None) => vec![Some((">=", (mj, n, 0.0))), Some(("<", (mj + 1.0, 0.0, 0.0)))],
        (Some(n), Some(p)) if mj == 0.0 && n == 0.0 => vec![Some((">=", (0.0, 0.0, p))), Some(("<", (0.0, 0.0, p + 1.0)))],
        (Some(n), Some(p)) if mj == 0.0 => vec![Some((">=", (0.0, n, p))), Some(("<", (0.0, n + 1.0, 0.0)))],
        (Some(n), Some(p)) => vec![Some((">=", (mj, n, p))), Some(("<", (mj + 1.0, 0.0, 0.0)))],
    }
}

fn tilde(p: [Option<f64>; 3]) -> Vec<Comp> {
    let [m, n, pa] = p;
    let Some(mj) = m else { return vec![None] };
    match (n, pa) {
        (None, _) => vec![Some((">=", (mj, 0.0, 0.0))), Some(("<", (mj + 1.0, 0.0, 0.0)))],
        (Some(n), None) => vec![Some((">=", (mj, n, 0.0))), Some(("<", (mj, n + 1.0, 0.0)))],
        (Some(n), Some(p)) => vec![Some((">=", (mj, n, p))), Some(("<", (mj, n + 1.0, 0.0)))],
    }
}

fn hyphen(from: [Option<f64>; 3], to: [Option<f64>; 3]) -> Vec<Comp> {
    let mut out = vec![];
    if let Some(f) = from[0] {
        out.push(Some((">=", (f, from[1].unwrap_or(0.0), from[2].unwrap_or(0.0)))));
    }
    if let Some(t) = to[0] {
        out.push(match (to[1], to[2]) {
            (None, _) => Some(("<", (t + 1.0, 0.0, 0.0))),
            (Some(n), None) => Some(("<", (t, n + 1.0, 0.0))),
            (Some(n), Some(p)) => Some(("<=", (t, n, p))),
        });
    }
    if out.is_empty() {
        out.push(None);
    }
    out
}

/// A comparator set (one `||` branch); `None` when the range text is invalid.
fn parse_set(set: &str) -> Option<Vec<Comp>> {
    static HY: OnceLock<Regex> = OnceLock::new();
    static GAP: OnceLock<Regex> = OnceLock::new();
    static CMP: OnceLock<Regex> = OnceLock::new();
    let hy = HY.get_or_init(|| Regex::new(&format!(r"^\s*({X}(?:\.{X}(?:\.{X})?)?)\s+-\s+({X}(?:\.{X}(?:\.{X})?)?)\s*$")).unwrap());
    if let Some(c) = hy.captures(set) {
        return Some(hyphen(partial(&c[1])?, partial(&c[2])?));
    }
    let gap = GAP.get_or_init(|| Regex::new(r"(<=|>=|<|>|=|\^|~>?)\s+").unwrap());
    let cmp_re = CMP.get_or_init(|| Regex::new(r"^(<=|>=|<|>|=|\^|~>|~)?(.*)$").unwrap());
    let joined = gap.replace_all(set, "$1").into_owned();
    let mut out = vec![];
    for tok in joined.split(|c: char| crate::config::is_js_space(c)).filter(|t| !t.is_empty()) {
        let c = cmp_re.captures(tok)?;
        let op = c.get(1).map_or("", |m| m.as_str());
        let p = partial(&c[2])?;
        out.extend(match op {
            "^" => caret(p),
            "~" | "~>" => tilde(p),
            _ => xrange(op, p)?,
        });
    }
    if out.is_empty() {
        out.push(None);
    }
    Some(out)
}

/// `semver.satisfies(version, range)` for a release `version` such as `17.0.2`.
pub fn satisfies(version: &str, range: &str) -> bool {
    let v = js_trim(version);
    if v.len() > MAX_LENGTH {
        return false;
    }
    let Some(c) = re().captures(v) else { return false };
    if c.get(4).is_some() {
        return false; // pre-release versions are not supported here
    }
    let n = |i: usize| c[i].parse::<f64>().unwrap_or(f64::NAN);
    let ver: V = (n(1), n(2), n(3));
    if (ver.0 > MAX_SAFE_INTEGER) || (ver.1 > MAX_SAFE_INTEGER) || (ver.2 > MAX_SAFE_INTEGER) {
        return false;
    }
    use std::cmp::Ordering::*;
    // One invalid `||` branch makes node-semver reject the whole range.
    let Some(sets) = range.split("||").map(parse_set).collect::<Option<Vec<_>>>() else { return false };
    sets.iter().any(|comps| {
        comps.iter().all(|c| match c {
            None => true,
            Some((op, w)) => {
                let o = cmp(ver, *w);
                match *op {
                    "<" => o == Less,
                    "<=" => o != Greater,
                    ">" => o == Greater,
                    ">=" => o != Less,
                    _ => o == Equal,
                }
            }
        })
    })
}
