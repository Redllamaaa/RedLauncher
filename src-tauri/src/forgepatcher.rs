//! Port of the former `forgepatcher.js`: runs a ForgeGradle3 server module's installer processors
//! (java -cp ... <Main-Class> ...) to patch the client jar. Golden-tested against Node-recorded fixtures (tests/forgepatcher_golden.rs).
//!
//! Input (`{server, cfg}`): `server.rawServer.{id,minecraftVersion}`, `server.modules[].{rawModule, isForgeGradle3, processors}`
//! and `cfg.{commonDir, javaExecutable}`. helios-core 2.3.0 modules have no `isForgeGradle3`/`processors`, so, as in the
//! original, a server with a `Forge` module fails with "m.isForgeGradle3 is not a function" (the Fabric 26.3 distribution never gets here).
use crate::config::{js_trim, path_join_all};
use crate::dl::fileutil::{library_dir, version_jar_path};
use crate::maven;
use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::Path;

type R<T> = Result<T, String>;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

struct Patcher<'a> {
    server: &'a Value,
    forge: Option<&'a Value>,
    common: &'a str,
    lib: String,
    sep: &'static str,
}

impl<'a> Patcher<'a> {
    /// `new ForgePatcher(server)`: the first `Forge` module that `isForgeGradle3()`.
    fn new(input: &'a Value, platform: &str) -> R<Self> {
        let server = &input["server"];
        let mut forge = None;
        for m in server["modules"].as_array().into_iter().flatten() {
            if m["rawModule"]["type"] != "Forge" {
                continue;
            }
            match m["isForgeGradle3"].as_bool() {
                None => return Err("m.isForgeGradle3 is not a function".into()),
                Some(true) => {
                    forge = Some(m);
                    break;
                }
                Some(false) => {}
            }
        }
        let common = text(&input["cfg"]["commonDir"]);
        Ok(Self { server, forge, common, lib: library_dir(common), sep: if platform == "win32" { ";" } else { ":" } })
    }

    fn needs_patching(&self) -> R<bool> {
        let Some(_) = self.forge else { return Ok(false) };
        let first = self.server["modules"].as_array().into_iter().flatten().find(|m| m["rawModule"]["type"] == "Forge");
        let id = first.map(|m| text(&m["rawModule"]["id"])).unwrap_or_default();
        Ok(!Path::new(&path_join_all(&[&self.lib, &maven::identifier_to_path(id, "jar")?])).exists())
    }

    fn lib_path(&self, id: &str) -> R<String> {
        Ok(path_join_all(&[&self.lib, &maven::identifier_as_path(id, "jar")?]))
    }

    fn main_class(&self, jar: &str) -> R<String> {
        let file = std::fs::File::open(jar).map_err(|_| "ADM-ZIP: Invalid filename")?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| "ADM-ZIP: Invalid or unsupported zip format. No END header found")?;
        let mut manifest = String::new();
        if let Ok(mut e) = zip.by_name("META-INF/MANIFEST.MF") {
            let mut raw = Vec::new();
            e.read_to_end(&mut raw).map_err(|e| e.to_string())?;
            manifest = String::from_utf8_lossy(&raw).into_owned();
        }
        if manifest.is_empty() {
            return Err("Unable to find the JAR manifest. Is the archive corrupted?".into());
        }
        let manifest = manifest.replace('\r', "");
        let line = manifest.split('\n').find(|l| l.starts_with("Main-Class")).ok_or("Cannot read properties of undefined (reading 'split')")?;
        match line.split(':').nth(1).filter(|m| !m.is_empty()) {
            Some(m) => Ok(js_trim(m).to_string()),
            None => Err("Unable to find the main class in the jar manifest. Is the archive corrupted?".into()),
        }
    }

    /// `[group:artifact:version]` is the library dir (the original passes the path as a second argument of `getLibraryDir`, which ignores it).
    fn normalize_arg(&self, argument: &str) -> R<String> {
        let forge = self.forge.ok_or("Cannot read properties of undefined (reading 'rawModule')")?;
        let mut values = Map::new();
        for (k, v) in forge["rawModule"]["installerVariables"].as_object().ok_or("Cannot convert undefined or null to object")? {
            let v = text(v);
            let v = if v.starts_with('[') {
                self.lib_path(v.get(1..v.len() - 1).unwrap_or(v))?
            } else {
                v.replace('\'', "")
            };
            values.insert(k.clone(), json!(v));
        }
        let patch = forge["rawModule"]["clientPatch"]["id"].as_str().ok_or("Cannot read properties of undefined (reading 'id')")?;
        values.insert("SIDE".into(), json!("client"));
        values.insert("MINECRAFT_JAR".into(), json!(version_jar_path(self.common, text(&self.server["rawServer"]["minecraftVersion"]))));
        values.insert("BINPATCH".into(), json!(path_join_all(&[&self.lib, &maven::identifier_as_path(patch, "lzma")?])));
        if argument.starts_with('[') && argument.ends_with(']') {
            return Ok(self.lib.clone());
        }
        let re = Regex::new(r"\{([A-Za-z0-9_-]+)\}").unwrap();
        Ok(re.replace_all(argument, |c: &Captures| values.get(&c[1]).map(|v| text(v).to_string()).unwrap_or_else(|| c[0].to_string())).into_owned())
    }

    /// One processor's `[java, ...args]`.
    fn command(&self, java: &str, processor: &Value) -> R<Vec<String>> {
        let java = if java.ends_with("javaw") {
            java.replacen("/javaw", "/java", 1)
        } else if java.ends_with("javaw.exe") {
            java.replacen("\\javaw.exe", "\\java.exe", 1)
        } else {
            java.to_string()
        };
        if !Path::new(&java).exists() {
            return Err(format!("Java executable not found: {java}"));
        }
        // The original builds a map of the normalized outputs that nothing reads; only a throw is observable.
        for (k, v) in processor["outputs"].as_object().into_iter().flatten() {
            self.normalize_arg(k)?;
            self.normalize_arg(text(v))?;
        }
        let jar = self.lib_path(text(&processor["jar"]))?;
        let mut cp = vec![jar.clone()];
        for c in processor["classpath"].as_array().ok_or("processor.classpath is not iterable")? {
            cp.push(self.lib_path(text(c))?);
        }
        let mut cmd = vec![java, "-cp".into(), cp.join(self.sep), self.main_class(&jar)?];
        let args = processor["args"].as_array().ok_or("Cannot read properties of undefined (reading 'map')")?;
        for (i, arg) in args.iter().enumerate() {
            let arg = text(arg);
            cmd.push(if i > 0 && args[i - 1] == "--input" && arg.starts_with('[') {
                path_join_all(&[&self.lib, &maven::identifier_to_path(&arg.replacen('[', "", 1).replacen(']', "", 1), "jar")?])
            } else {
                self.normalize_arg(arg)?
            });
        }
        Ok(cmd)
    }
}

/// `new ForgePatcher(server).needsPatching()`.
pub fn needs_patching(input: &Value, platform: &str) -> R<bool> {
    Patcher::new(input, platform)?.needs_patching()
}

/// `new ForgePatcher(server).patch()`; `run` executes one `[java, ...args]` and fails on a non-zero exit.
pub fn patch(input: &Value, platform: &str, mut run: impl FnMut(&[String]) -> R<()>) -> R<()> {
    let p = Patcher::new(input, platform)?;
    let forge = p.forge.ok_or("Cannot read properties of undefined (reading 'processors')")?;
    for processor in forge["processors"].as_array().ok_or("processors is not iterable")? {
        run(&p.command(text(&input["cfg"]["javaExecutable"]), processor)?)?;
    }
    Ok(())
}

/// Runs java in the launcher's cwd (the original passes `this.gameDir`, which is never set) and logs its output like `[Patcher]`.
fn run_java(cmd: &[String]) -> R<()> {
    let out = std::process::Command::new(&cmd[0]).args(&cmd[1..]).stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    for s in [&out.stdout, &out.stderr] {
        String::from_utf8_lossy(s).trim().split('\n').for_each(|l| eprintln!("\x1b[33m[Patcher]\x1b[0m {l}"));
    }
    if out.status.code() == Some(0) { Ok(()) } else { Err("Unable to patch the game".into()) }
}

/// `needsPatching` / `patch` with the input described at the top; blocks until the patch is done.
pub fn call(op: &str, a: &[Value], platform: &str) -> R<Option<Value>> {
    let input = a.first().ok_or("Cannot read properties of undefined (reading 'modules')")?;
    match op {
        "needsPatching" => needs_patching(input, platform).map(|b| Some(json!(b))),
        "patch" => patch(input, platform, run_java).map(|_| None),
        other => Err(format!("unknown forgepatcher op {other}")),
    }
}
