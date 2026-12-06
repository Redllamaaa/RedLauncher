//! Port of helios-core's `dl` (`dist/dl/`): hash validation, the download engine, the Mojang and
//! distribution index processors and the full-repair flow. Checked against the Node original in
//! `tests/dl_golden.rs`. Differences are listed in `RUST_PORT.md`.
pub mod api;
pub mod distro;
pub mod engine;
pub mod fileutil;
pub mod mojang;
pub mod repair;

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgo {
    Sha1,
    Sha256,
    Md5,
}

impl HashAlgo {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "sha1" => Some(Self::Sha1),
            "sha256" => Some(Self::Sha256),
            "md5" => Some(Self::Md5),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Md5 => "md5",
        }
    }
}

/// `Asset`: one file that has to be on disk. `hash` is `None` when the index declares none.
#[derive(Debug, Clone)]
pub struct Asset {
    pub id: String,
    pub hash: Option<String>,
    pub algo: HashAlgo,
    pub size: u64,
    pub url: String,
    pub path: String,
}

impl Asset {
    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "hash": self.hash, "algo": self.algo.name(), "size": self.size, "url": self.url, "path": self.path })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// got `HTTPError`.
    Http(u16),
    /// got `RequestError`: the server did not respond (`ECONNREFUSED`, `ENOTFOUND`, ...).
    NoResponse(String),
    /// got `ReadError` (`ECONNRESET`: the body was cut off).
    Read(String),
    /// `AssetGuardError`.
    Guard,
    /// A JS `TypeError` (reading a property of `undefined`).
    Type,
    /// Anything else (a file system error, ...).
    Other,
}

/// An error of the dl code, with what the receiver's `parseError` would show the user.
#[derive(Debug, Clone)]
pub struct DlError {
    pub kind: Kind,
    pub message: String,
}

impl DlError {
    pub fn guard(m: impl Into<String>) -> Self {
        Self { kind: Kind::Guard, message: m.into() }
    }
    pub fn type_error(m: impl Into<String>) -> Self {
        Self { kind: Kind::Type, message: m.into() }
    }
    pub fn other(m: impl Into<String>) -> Self {
        Self { kind: Kind::Other, message: m.into() }
    }
    /// `FullRepairReceiver.parseError`: only request errors have a friendly text.
    pub fn displayable(&self) -> Option<String> {
        match &self.kind {
            Kind::Http(code) => Some(format!("Error during request (HTTP Response {code})")),
            Kind::NoResponse(code) => Some(format!("Request received no response ({code}).")),
            Kind::Read(code) => Some(format!("Read Error ({code}): {}.", self.message)),
            _ => None,
        }
    }
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Http(_) => "HTTPError",
            Kind::NoResponse(_) => "RequestError",
            Kind::Read(_) => "ReadError",
            Kind::Guard => "AssetGuardError",
            Kind::Type => "TypeError",
            Kind::Other => "Error",
        }
    }
    pub fn code(&self) -> Option<String> {
        match &self.kind {
            Kind::Http(_) => Some("ERR_NON_2XX_3XX_RESPONSE".into()),
            Kind::NoResponse(c) | Kind::Read(c) => Some(c.clone()),
            _ => None,
        }
    }
}

impl std::fmt::Display for DlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type R<T> = Result<T, DlError>;

/// `Math.trunc` style progress percent.
pub fn percent(done: u64, total: u64) -> u64 {
    ((done as f64 / total as f64) * 100.0).trunc() as u64
}
