//! `DownloadEngine`: `downloadFile` (10 retries, one second apart, for "no response" and
//! connection-reset errors only) and `downloadQueue` (15 at a time).
//! Deviations from the original: connecting and waiting for the response headers time out after
//! 30 s (got had no timeout, so a dead server hung the launcher; a timeout counts as `ETIMEDOUT`,
//! which is retried), and after the first failed download of a queue the others are stopped
//! instead of running on in the background.
use super::{DlError, Kind, R};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const MAX_RETRIES: u32 = 10;
const CONCURRENCY: usize = 15;

#[derive(Debug, Clone)]
pub struct Cfg {
    /// The pause before a retry (one second in the original).
    pub retry_wait: Duration,
}

impl Default for Cfg {
    fn default() -> Self {
        Self { retry_wait: Duration::from_secs(1) }
    }
}

/// got's `downloadProgress`: `total` is 0 when the server sent no length.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub transferred: u64,
    pub total: u64,
}

/// One agent for the whole process: it pools connections across the 15 workers and retries.
pub fn agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(30)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .build()
                .into()
        })
        .clone()
}

/// The `host:port` that node's `connect ECONNREFUSED host:port` names.
fn authority(url: &str) -> String {
    url.parse::<ureq::http::Uri>()
        .ok()
        .and_then(|u| {
            let port = u.port_u16().unwrap_or(if u.scheme_str() == Some("https") { 443 } else { 80 });
            u.host().map(|h| format!("{h}:{port}"))
        })
        .unwrap_or_default()
}

fn io_code(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match e.kind() {
        ConnectionRefused => "ECONNREFUSED",
        TimedOut => "ETIMEDOUT",
        _ => "ECONNRESET",
    }
}

/// A transport failure before any response: got's plain `RequestError`.
pub fn request_error(e: &ureq::Error, url: &str) -> DlError {
    let (code, verb) = match e {
        ureq::Error::Io(io) => (io_code(io), "connect"),
        ureq::Error::HostNotFound => ("ENOTFOUND", "getaddrinfo"),
        ureq::Error::Timeout(_) => ("ETIMEDOUT", "connect"),
        ureq::Error::ConnectionFailed => ("ECONNREFUSED", "connect"),
        _ => ("ECONNRESET", "read"),
    };
    let auth = authority(url);
    let message = if verb == "getaddrinfo" {
        format!("getaddrinfo ENOTFOUND {}", auth.rsplit_once(':').map_or("", |h| h.0))
    } else {
        format!("{verb} {code} {auth}")
    };
    DlError { kind: Kind::NoResponse(code.into()), message }
}

pub fn http_error(status: u16) -> DlError {
    let reason = ureq::http::StatusCode::from_u16(status).ok().and_then(|s| s.canonical_reason()).unwrap_or("");
    DlError { kind: Kind::Http(status), message: format!("Response code {status} ({reason})") }
}

fn retryable(e: &DlError) -> bool {
    match &e.kind {
        Kind::NoResponse(_) => true,
        Kind::Read(code) => code == "ECONNRESET",
        _ => false,
    }
}

/// Downloads `url` into `path`. With `resume`, continues after the bytes already in `path` when the
/// server answers `206 Partial Content`; any other answer starts the file over.
fn attempt(url: &str, path: &Path, resume: bool, on_progress: &mut dyn FnMut(Progress), cancel: Option<&AtomicBool>) -> R<()> {
    let have = if resume { std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) } else { 0 };
    let mut req = agent().get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let resp = req.call().map_err(|e| request_error(&e, url))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(http_error(status));
    }
    let resumed = have > 0 && status == 206;
    let mut file = if resumed {
        std::fs::OpenOptions::new().append(true).open(path)
    } else {
        std::fs::File::create(path)
    }
    .map_err(|e| DlError::other(e.to_string()))?;
    let start = if resumed { have } else { 0 };
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).map_or(0, |n| n + start);
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let (mut buf, mut transferred) = (vec![0u8; 64 * 1024], start);
    loop {
        if cancel.map_or(false, |c| c.load(Ordering::Relaxed)) {
            return Err(DlError::other("download cancelled"));
        }
        let n = reader.read(&mut buf).map_err(|_| DlError { kind: Kind::Read("ECONNRESET".into()), message: "The server aborted pending request".into() })?;
        if n == 0 {
            return Ok(());
        }
        file.write_all(&buf[..n]).map_err(|e| DlError::other(e.to_string()))?;
        transferred += n as u64;
        on_progress(Progress { transferred, total });
    }
}

pub fn download_file(url: &str, path: &str, cfg: &Cfg, mut on_progress: impl FnMut(Progress)) -> R<()> {
    download_file_cancellable(url, path, cfg, &mut on_progress, None)
}

pub fn download_file_cancellable(url: &str, path: &str, cfg: &Cfg, on_progress: &mut dyn FnMut(Progress), cancel: Option<&AtomicBool>) -> R<()> {
    let p = Path::new(path);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| DlError::other(e.to_string()))?;
    }
    // Download beside the target and rename when complete: a cut-off download is never mistaken
    // for a finished file (a file with no declared hash is "valid" as soon as it exists).
    let mut part = p.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let _ = std::fs::remove_file(&part); // a leftover from an earlier run is not resumed
    let mut retries = 0;
    loop {
        if retries > 0 {
            eprintln!("[DownloadEngine] Retry attempt #{retries} for {url}.");
        }
        let err = match attempt(url, &part, retries > 0, on_progress, cancel) {
            Ok(()) => return std::fs::rename(&part, p).map_err(|e| DlError::other(e.to_string())),
            Err(e) => e,
        };
        retries += 1;
        if retries <= MAX_RETRIES && retryable(&err) && cancel.map_or(true, |c| !c.load(Ordering::Relaxed)) {
            on_progress(Progress { transferred: 0, total: 0 }); // reset this asset: it starts over
            std::thread::sleep(cfg.retry_wait);
        } else {
            if retries > MAX_RETRIES {
                eprintln!("[DownloadEngine] Maximum retries attempted for {url}. Rethrowing exception.");
            } else {
                eprintln!("[DownloadEngine] Unknown or unretryable exception thrown during request to {url}. Rethrowing exception.");
            }
            let _ = std::fs::remove_file(&part);
            return Err(err);
        }
    }
}

pub fn expected_download_size(assets: &[super::Asset]) -> u64 {
    assets.iter().map(|a| a.size).sum()
}

/// `downloadQueue`: `on_progress` gets the bytes received so far over all assets. Returns the bytes
/// received per asset id.
pub fn download_queue(assets: &[super::Asset], cfg: &Cfg, on_progress: &(dyn Fn(u64) + Sync)) -> R<HashMap<String, u64>> {
    // (received over all assets, received per id); signed because a retry takes bytes back.
    let totals: Mutex<(i64, HashMap<String, i64>)> = Mutex::new((0, assets.iter().map(|a| (a.id.clone(), 0)).collect()));
    let next = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    let first_error: Mutex<Option<DlError>> = Mutex::new(None);
    std::thread::scope(|s| {
        for _ in 0..CONCURRENCY.min(assets.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(asset) = assets.get(i) else { return };
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let mut each = |p: Progress| {
                    let mut t = totals.lock().unwrap();
                    let prev = t.1.insert(asset.id.clone(), p.transferred as i64).unwrap_or(0);
                    t.0 += p.transferred as i64 - prev;
                    on_progress(t.0.max(0) as u64);
                };
                if let Err(e) = download_file_cancellable(&asset.url, &asset.path, cfg, &mut each, Some(&cancel)) {
                    let mut fe = first_error.lock().unwrap();
                    if fe.is_none() {
                        *fe = Some(e);
                    }
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
            });
        }
    });
    if let Some(e) = first_error.into_inner().unwrap() {
        return Err(e);
    }
    Ok(totals.into_inner().unwrap().1.into_iter().map(|(k, v)| (k, v.max(0) as u64)).collect())
}
