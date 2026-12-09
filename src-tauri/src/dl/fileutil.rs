//! `common/util/FileUtils`: hashing and the version/library paths.
use super::HashAlgo;
use crate::config::path_join_all;
use md5::Md5;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::io::Read;
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn run<D: Digest>(mut d: D, r: &mut impl Read) -> std::io::Result<String> {
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&d.finalize()));
        }
        d.update(&buf[..n]);
    }
}

fn calc(r: &mut impl Read, algo: HashAlgo) -> std::io::Result<String> {
    match algo {
        HashAlgo::Sha1 => run(Sha1::new(), r),
        HashAlgo::Sha256 => run(Sha256::new(), r),
        HashAlgo::Md5 => run(Md5::new(), r),
    }
}

pub fn calculate_hash_by_buffer(buf: &[u8], algo: HashAlgo) -> String {
    let mut r = buf;
    calc(&mut r, algo).expect("reading a slice cannot fail")
}

pub fn calculate_hash(path: &str, algo: HashAlgo) -> std::io::Result<String> {
    calc(&mut std::fs::File::open(path)?, algo)
}

/// `validateLocalFile`: the file exists and, when a hash is given, matches it (exact string
/// compare, so an upper-case hash does not match). Any read error counts as invalid.
pub fn validate_local_file(path: &str, algo: HashAlgo, hash: Option<&str>) -> bool {
    if !Path::new(path).exists() {
        return false;
    }
    let Some(hash) = hash else { return true };
    match calculate_hash(path, algo) {
        Ok(h) => h == hash,
        Err(e) => {
            eprintln!("[FileUtils] Failed to calculate hash. {e}");
            false
        }
    }
}

/// `f` over `items` on every core, results in input order.
pub fn par_map<T: Sync, U: Send>(items: &[T], f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = items.len().div_ceil(n).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = items.chunks(chunk).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("validation thread panicked")).collect()
    })
}

/// Asset objects are stored under their own hash, so a file of the right size is taken as good
/// (hashing ~2800 of them on every launch is what this avoids). No known size: hash it.
pub fn validate_asset_object(path: &str, hash: &str, size: u64) -> bool {
    if size == 0 {
        return validate_local_file(path, HashAlgo::Sha1, Some(hash));
    }
    std::fs::metadata(path).is_ok_and(|m| m.len() == size)
}

pub fn version_json_path(common_dir: &str, version: &str) -> String {
    path_join_all(&[common_dir, "versions", version, &format!("{version}.json")])
}

pub fn version_jar_path(common_dir: &str, version: &str) -> String {
    path_join_all(&[common_dir, "versions", version, &format!("{version}.jar")])
}

pub fn library_dir(common_dir: &str) -> String {
    path_join_all(&[common_dir, "libraries"])
}
