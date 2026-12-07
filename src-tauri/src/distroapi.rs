//! Port of helios-core's `DistributionAPI` (`common/distribution/DistributionAPI.js`):
//! fetch `distribution.json` from the remote URL, cache it next to the launcher config, fall back
//! to the cache (or the dev file in dev mode), and build the distribution model.
//! Checked against the Node original (with its `got` HTTP client) in `tests/distroapi_golden.rs`
//! using a local HTTP server: requests made, results, and the files left on disk.
//!
//! HTTP behavior follows `got` 11's defaults where it is observable: GET with up to 2 retries on
//! 408/413/429/500/502/503/504/521/522/524 and on connection errors, waiting 1 s then 2 s.
//! Deviations: no random jitter on the wait, `Retry-After` is ignored, and the whole request has a
//! 30 s timeout (`got` had none, so a stalled server would hang the launcher forever).
use crate::config::path_join_all;
use crate::distribution;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::Duration;

type R<T> = Result<T, String>;

const DISTRO_FILE: &str = "distribution.json";
const DISTRO_FILE_DEV: &str = "distribution_dev.json";
const RETRY_STATUS: [u16; 10] = [408, 413, 429, 500, 502, 503, 504, 521, 522, 524];
const RETRIES: u32 = 2;

/// What the JS object holds in fields; the renderer sends it with every call.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub launcher_dir: String,
    pub common_dir: String,
    pub instance_dir: String,
    pub remote_url: String,
    pub dev_mode: bool,
    /// `process.platform` / `process.arch` in Node's naming (for the Java option merge).
    pub platform: String,
    pub arch: String,
}

#[derive(Default)]
pub struct DistributionApi {
    raw: Option<Value>,
    /// The built model (`distribution::build` output). `None` while nothing was built, or after a
    /// build failed (the JS keeps `rawDistribution` set then, and returns `undefined`).
    model: Option<Value>,
    /// Waits between retries; shortened in tests that are not about timing.
    pub retry_wait_unit: Option<Duration>,
}

impl DistributionApi {
    /// The built model, as last loaded.
    pub fn model(&self) -> Option<&Value> {
        self.model.as_ref()
    }

    fn build(&mut self, raw: &Value, p: &Params) -> R<()> {
        self.model = Some(distribution::build(raw.clone(), &p.common_dir, &p.instance_dir, &p.platform, &p.arch)?);
        Ok(())
    }

    /// `getDistribution()`. `Ok(None)` is JS `undefined`.
    pub fn get_distribution(&mut self, p: &Params) -> R<Option<Value>> {
        if self.raw.is_none() {
            let raw = self.load_distribution(p)?;
            self.raw = Some(raw.clone());
            self.model = None;
            self.build(&raw, p)?;
        }
        Ok(self.model.clone())
    }

    pub fn get_distribution_local_load_only(&mut self, p: &Params) -> R<Option<Value>> {
        if self.raw.is_none() {
            let raw = self.pull_local(p).ok_or("FATAL: Unable to load distribution from local disk.")?;
            self.raw = Some(raw.clone());
            self.model = None;
            self.build(&raw, p)?;
        }
        Ok(self.model.clone())
    }

    pub fn refresh_distribution_or_fallback(&mut self, p: &Params) -> R<Option<Value>> {
        match self.load_distribution_nullable(p)? {
            None => {
                eprintln!("Failed to refresh distribution, falling back to current load (if exists).");
                Ok(self.model.clone())
            }
            Some(raw) => {
                self.raw = Some(raw.clone());
                self.build(&raw, p)?;
                Ok(self.model.clone())
            }
        }
    }

    fn load_distribution(&self, p: &Params) -> R<Value> {
        self.load_distribution_nullable(p)?
            .ok_or_else(|| "FATAL: Unable to load distribution from remote server or local disk.".to_string())
    }

    fn load_distribution_nullable(&self, p: &Params) -> R<Option<Value>> {
        if !p.dev_mode {
            match self.pull_remote(p) {
                Some(distro) => {
                    write_json(&path_join_all(&[&p.launcher_dir, DISTRO_FILE]), &distro)?;
                    Ok(Some(distro))
                }
                None => Ok(self.pull_local(p)),
            }
        } else {
            Ok(self.pull_local(p))
        }
    }

    /// `None` for any failure or a JSON `null` body, as `data == null` in the original.
    fn pull_remote(&self, p: &Params) -> Option<Value> {
        let unit = self.retry_wait_unit.unwrap_or(Duration::from_secs(1));
        let mut attempt = 0u32;
        loop {
            match fetch_json(&p.remote_url) {
                Ok(v) => return Some(v).filter(|v| !v.is_null()),
                Err(e) => {
                    if e.retryable && attempt < RETRIES {
                        attempt += 1;
                        std::thread::sleep(unit * 2u32.pow(attempt - 1));
                        continue;
                    }
                    eprintln!("Error during Pull Remote request: {}", e.message);
                    return None;
                }
            }
        }
    }

    fn pull_local(&self, p: &Params) -> Option<Value> {
        let file = if p.dev_mode { DISTRO_FILE_DEV } else { DISTRO_FILE };
        read_distribution_from_file(&path_join_all(&[&p.launcher_dir, file]))
    }
}

/// `fs-extra`'s `writeJson`: compact JSON plus a final newline; does not create directories.
fn write_json(path: &str, v: &Value) -> R<()> {
    let mut text = serde_json::to_string(v).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(path, text).map_err(|e| e.to_string())
}

fn read_distribution_from_file(path: &str) -> Option<Value> {
    if Path::new(path).exists() {
        let raw = fs::read(path).ok()?;
        match serde_json::from_slice(&raw) {
            Ok(v) => Some(v),
            Err(_) => {
                eprintln!("Malformed distribution file at {path}");
                None
            }
        }
    } else {
        eprintln!("No distribution file found at {path}!");
        None
    }
}

struct FetchError {
    message: String,
    retryable: bool,
}

fn fetch_json(url: &str) -> Result<Value, FetchError> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get(url).call().map_err(|e| FetchError {
        retryable: match &e {
            ureq::Error::StatusCode(code) => RETRY_STATUS.contains(code),
            ureq::Error::Io(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::Timeout(_) => true,
            _ => false,
        },
        message: e.to_string(),
    })?;
    let body = resp.body_mut().read_to_string().map_err(|e| FetchError { message: e.to_string(), retryable: true })?;
    // got 11: an empty body is the empty string (not a parse error), which is then not `null`.
    if body.is_empty() {
        return Ok(Value::String(String::new()));
    }
    // A body that is not JSON is a `ParseError` in got: not retried.
    serde_json::from_str(&body).map_err(|e| FetchError { message: e.to_string(), retryable: false })
}
