//! The bits of `got` that helios-core's auth clients rely on: JSON-or-text bodies, HTTP errors that
//! still carry their body, and a transport/parse/HTTP failure split.
use serde_json::Value;
use std::time::Duration;

pub enum Failure {
    /// Non-2xx response; `body` is the parsed JSON, or the raw text when it is not JSON.
    Http { status: u16, body: Value },
    /// No response (refused, reset, DNS...). `not_found` is Node's `ENOTFOUND`.
    Transport { not_found: bool, msg: String },
    /// 2xx with a body that is not JSON (got's `ParseError`).
    Parse,
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Failure::Http { status, .. } => format!("Response code {status}"),
            Failure::Transport { msg, .. } => msg.clone(),
            Failure::Parse => "Unexpected token in JSON".into(),
        }
    }
}

pub enum Body<'a> {
    None,
    Json(&'a Value),
    Form(&'a [(&'a str, String)]),
}

/// application/x-www-form-urlencoded as `URLSearchParams` writes it.
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Sends one request and returns `(status, parsed body)`. An empty body is `""`, as in got.
pub fn send(method: &str, url: &str, headers: &[(&str, String)], body: Body) -> Result<(u16, Value), Failure> {
    // `got` had no timeout; 30 s instead of hanging forever.
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(30))).build().into());
    let mut req = ureq::http::Request::builder().method(method).uri(url).header("Accept", "application/json");
    for (k, v) in headers {
        req = req.header(*k, v);
    }
    let payload = match body {
        Body::None => String::new(),
        Body::Json(v) => {
            req = req.header("Content-Type", "application/json");
            v.to_string()
        }
        Body::Form(pairs) => {
            req = req.header("Content-Type", "application/x-www-form-urlencoded");
            pairs.iter().map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v))).collect::<Vec<_>>().join("&")
        }
    };
    // Node's ENOTFOUND (getaddrinfo: no such host); a temporary failure (EAI_AGAIN) is not.
    let transport = |e: ureq::Error| {
        let msg = e.to_string();
        let not_found = matches!(e, ureq::Error::HostNotFound)
            || ["Name or service not known", "No address associated", "nodename nor servname", "No such host is known"].iter().any(|m| msg.contains(m));
        Failure::Transport { not_found, msg }
    };
    let req = req.body(payload).map_err(|e| Failure::Transport { not_found: false, msg: e.to_string() })?;
    let mut resp = agent.run(req).map_err(transport)?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(transport)?;
    let ok = (200..300).contains(&status);
    let parsed = if text.is_empty() { Some(Value::String(String::new())) } else { serde_json::from_str(&text).ok() };
    match (ok, parsed) {
        (true, Some(body)) => Ok((status, body)),
        (true, None) => Err(Failure::Parse),
        (false, body) => Err(Failure::Http { status, body: body.unwrap_or(Value::String(text)) }),
    }
}

/// `${v}` in a JS template literal.
pub fn js_str(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}
