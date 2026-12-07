//! The renderer's entry to the dl port (`/dl_call`): helios-core's `FullRepair`,
//! `DistributionIndexProcessor.loadModLoaderVersionJson`, `MojangIndexProcessor.getVersionJson`,
//! `downloadFile` and `validateLocalFile`. Calls block until done (the renderer uses an async
//! `fetch`); progress messages go to `queue`, which the renderer drains meanwhile.
use super::distro::DistroProcessor;
use super::engine::{self, Cfg};
use super::fileutil::validate_local_file;
use super::mojang::{Endpoints, MojangProcessor};
use super::repair::{error_message, Env, Receiver, Validate};
use super::{DlError, HashAlgo};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Default)]
pub struct State {
    // ponytail: one repair at a time, as in the launcher; a second `validate` replaces the first.
    receiver: Mutex<Option<Receiver>>,
    queue: Mutex<Vec<Value>>,
}

fn s(a: &[Value], i: usize) -> String {
    a.get(i).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub fn call(st: &State, op: &str, a: &[Value], platform: &str, arch: &str) -> Result<Option<Value>, String> {
    call_with(st, op, a, platform, arch, &|m: Value| st.queue.lock().unwrap().push(m))
}

/// `call` with the progress messages going to `push` instead of the queue (the Rust launch uses it).
pub fn call_with(st: &State, op: &str, a: &[Value], platform: &str, arch: &str, push: &(dyn Fn(Value) + Sync)) -> Result<Option<Value>, String> {
    let env = || Env { platform: platform.into(), arch: arch.into(), endpoints: Endpoints::default(), retry_unit: Duration::from_secs(1), cfg: Cfg::default() };
    // FullRepair rejects with the `error` message (it carries `displayable`).
    let repair = |r: Result<(), DlError>| Ok(Some(match r { Ok(()) => json!({}), Err(e) => json!({ "error": error_message(&e) }) }));
    match op {
        "validate" => {
            let m = Validate { common_dir: s(a, 0), instance_dir: s(a, 1), launcher_dir: s(a, 2), server_id: s(a, 3), dev_mode: a.get(4).and_then(Value::as_bool).unwrap_or(false) };
            let mut rc = Receiver::new(env());
            let r = rc.validate(&m, push);
            *st.receiver.lock().unwrap() = Some(rc);
            repair(r)
        }
        "download" => {
            let mut g = st.receiver.lock().unwrap();
            repair(g.get_or_insert_with(|| Receiver::new(env())).download(push))
        }
        "destroy" => {
            *st.receiver.lock().unwrap() = None;
            Ok(None)
        }
        "drain" => Ok(Some(Value::Array(std::mem::take(&mut *st.queue.lock().unwrap())))),
        "downloadFile" => engine::download_file(&s(a, 0), &s(a, 1), &Cfg::default(), |p| push(json!({ "transferred": p.transferred }))).map(|_| None).map_err(|e| e.message),
        "validateLocalFile" => {
            let algo = HashAlgo::parse(&s(a, 1)).ok_or("unknown hash algorithm")?;
            Ok(Some(json!(validate_local_file(&s(a, 0), algo, a.get(2).and_then(Value::as_str)))))
        }
        "getVersionJson" => MojangProcessor::new(&s(a, 0), &s(a, 1), platform, arch).get_version_json().map(Some).map_err(|e| e.message),
        "loadModLoaderVersionJson" => DistroProcessor::new(&s(a, 0), a.get(1).cloned().unwrap_or(Value::Null), &s(a, 2)).load_mod_loader_version_json().map(Some).map_err(|e| e.message),
        other => Err(format!("unknown dl op {other}")),
    }
}
