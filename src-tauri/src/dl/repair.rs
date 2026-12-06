//! `FullRepairReceiver`: validate the install against the Mojang and distribution indexes, then
//! download what is missing. The Node original runs in a child process and talks over IPC; here
//! `send` takes the messages it would have sent. Errors are returned (the executor's job is to
//! turn the first one into an `error` message, see `error_message`).
use super::distro::DistroProcessor;
use super::engine::{self, Cfg};
use super::fileutil::validate_local_file;
use super::mojang::{Endpoints, MojangProcessor};
use super::{percent, Asset, DlError, R};
use crate::distroapi::{DistributionApi, Params};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;

pub struct Validate {
    pub launcher_dir: String,
    pub common_dir: String,
    pub instance_dir: String,
    pub server_id: String,
    pub dev_mode: bool,
}

/// Node's `process.platform` / `process.arch`, plus what tests shorten or redirect.
pub struct Env {
    pub platform: String,
    pub arch: String,
    pub endpoints: Endpoints,
    pub retry_unit: Duration,
    pub cfg: Cfg,
}

pub struct Receiver {
    env: Env,
    mojang: Option<MojangProcessor>,
    distro: Option<DistroProcessor>,
    assets: Vec<Asset>,
}

impl Receiver {
    pub fn new(env: Env) -> Self {
        Self { env, mojang: None, distro: None, assets: vec![] }
    }

    pub fn validate(&mut self, m: &Validate, send: &dyn Fn(Value)) -> R<()> {
        let mut api = DistributionApi::default();
        let params = Params {
            launcher_dir: m.launcher_dir.clone(),
            common_dir: m.common_dir.clone(),
            instance_dir: m.instance_dir.clone(),
            remote_url: String::new(),
            dev_mode: m.dev_mode,
            platform: self.env.platform.clone(),
            arch: self.env.arch.clone(),
        };
        let model = api.get_distribution_local_load_only(&params).map_err(DlError::other)?.ok_or_else(|| DlError::other("distribution is undefined"))?;
        let mc = model["servers"]
            .as_array()
            .and_then(|s| s.iter().find(|s| s["rawServer"]["id"].as_str() == Some(&m.server_id)))
            .and_then(|s| s["rawServer"]["minecraftVersion"].as_str().map(String::from))
            .ok_or_else(|| DlError::type_error("Cannot read properties of null (reading 'rawServer')"))?;
        let mut mojang = MojangProcessor::new(&m.common_dir, &mc, &self.env.platform, &self.env.arch);
        mojang.endpoints = self.env.endpoints.clone();
        mojang.retry_unit = self.env.retry_unit;
        let distro = DistroProcessor::new(&m.common_dir, model, &m.server_id);
        mojang.init()?;
        let stages = mojang.total_stages() + distro.total_stages();
        let mut done = 0;
        let mut progress = || {
            done += 1;
            send(json!({ "response": "validateProgress", "percent": percent(done, stages) }));
        };
        let mut assets = mojang.validate(&mut progress)?.all();
        assets.extend(distro.validate(&mut progress)?);
        send(json!({ "response": "validateComplete", "invalidCount": assets.len() }));
        (self.mojang, self.distro, self.assets) = (Some(mojang), Some(distro), assets);
        Ok(())
    }

    pub fn download(&mut self, send: &(dyn Fn(Value) + Sync)) -> R<()> {
        let expected = engine::expected_download_size(&self.assets);
        let last = Mutex::new(0u64); // whole numbers only, to keep the IPC channel quiet
        let received = engine::download_queue(&self.assets, &self.env.cfg, &|got| {
            let next = percent(got, expected);
            let mut cur = last.lock().unwrap();
            if *cur != next {
                *cur = next;
                send(json!({ "response": "downloadProgress", "percent": next }));
            }
        })?;
        for a in &self.assets {
            if received.get(&a.id) != Some(&a.size) {
                eprintln!("[FullRepairReceiver] Asset {} declared a size of {} bytes, but {:?} were received!", a.id, a.size, received.get(&a.id));
                if !validate_local_file(&a.path, a.algo, a.hash.as_deref()) {
                    eprintln!("[FullRepairReceiver] Hashes do not match, {} may be corrupted.", a.id);
                }
            }
        }
        if let Some(m) = &self.mojang {
            m.post_download();
        }
        if let Some(d) = &self.distro {
            d.post_download()?;
        }
        send(json!({ "response": "downloadComplete" }));
        Ok(())
    }
}

/// What `ReceiverExecutor` sends for the first error.
pub fn error_message(e: &DlError) -> Value {
    json!({ "response": "error", "displayable": e.displayable(), "errorName": e.name(), "errorMessage": e.message })
}
