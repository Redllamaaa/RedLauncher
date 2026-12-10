//! Port of the former `processbuilder.js`: builds the Java launch arguments (classpath, Forge /
//! Fabric / LiteLoader handling, mod lists) and extracts the natives.
//!
//! `build` is pure apart from the files the original writes (mod lists, natives). Everything it
//! used to read from `ConfigManager` / `process` / `os` comes in through the input:
//! `{ server, vanillaManifest, modManifest, authUser, launcherVersion, tempNativePath,
//!    cfg: { instanceDir, commonDir, modConfig, maxRAM, minRAM, jvmOptions, fullscreen, width, height, autoConnect },
//!    env: { platform, arch, osRelease, appJsDir } }`
//! where `server` is a server of `distribution::build`. The result is the argument list (JS values:
//! a few are numbers or booleans; `spawn` stringifies them like Node does).
use crate::config::{js_number, js_parse_int, js_trim, path_join_all};
use crate::distribution::truthy;
use crate::maven::{self, Components};
use crate::mojangutils::{get_mojang_os, is_library_compatible, mc_version_at_least};
use regex::{NoExpand, Regex};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::sync::{atomic::Ordering, OnceLock};

type R<T> = Result<T, String>;
const TE: &str = "TypeError";

/// `v.key` where a missing property is `undefined` (`Null`); reading from `undefined` throws.
fn at<'a>(v: &'a Value, key: &str) -> R<&'a Value> {
    match v {
        Value::Null => Err(TE.into()),
        _ => Ok(v.get(key).unwrap_or(&Value::Null)),
    }
}

fn text<'a>(v: &'a Value) -> R<&'a str> {
    v.as_str().ok_or_else(|| TE.to_string())
}

/// `list.concat(x)`.
fn concat(list: &mut Vec<Value>, x: &Value) {
    match x {
        Value::Array(a) => list.extend(a.iter().cloned()),
        other => list.push(other.clone()),
    }
}

fn arg_discovery() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\$\{*(.*)\}").unwrap())
}

/// A module of the distribution model, with the lookups of `HeliosModule`.
struct Module<'a>(&'a Value);

impl<'a> Module<'a> {
    fn ty(&self) -> &'a str {
        self.0["rawModule"]["type"].as_str().unwrap_or("")
    }
    fn path(&self) -> &'a str {
        self.0["localPath"].as_str().unwrap_or("")
    }
    fn subs(&self) -> Vec<Module<'a>> {
        self.0["subModules"].as_array().map(|a| a.iter().map(Module).collect()).unwrap_or_default()
    }
    fn required(&self) -> &'a Value {
        &self.0["required"]
    }
    fn comps(&self) -> R<Components> {
        let c = at(self.0, "mavenComponents")?;
        let st = |k: &str| c.get(k).and_then(Value::as_str).map(String::from);
        Ok(Components { group: st("group").ok_or(TE)?, artifact: st("artifact").ok_or(TE)?, version: st("version"), classifier: st("classifier"), extension: st("extension").ok_or(TE)? })
    }
    fn versionless(&self) -> R<String> {
        let c = self.comps()?;
        Ok(maven::components_to_versionless_identifier(&c.group, &c.artifact, c.classifier.as_deref()))
    }
    fn extensionless(&self) -> R<String> {
        let c = self.comps()?;
        Ok(maven::components_to_extensionless_identifier(&c.group, &c.artifact, c.version.as_deref(), c.classifier.as_deref()))
    }
    fn identifier(&self) -> R<String> {
        let c = self.comps()?;
        Ok(maven::components_to_identifier(&c.group, &c.artifact, c.version.as_deref(), c.classifier.as_deref(), Some(&c.extension)))
    }
}

/// `ProcessBuilder.isModEnabled`, as the truthiness the callers use.
fn is_mod_enabled(mod_cfg: Option<&Value>, required: &Value) -> bool {
    match mod_cfg {
        Some(v) if !v.is_null() => match v {
            Value::Bool(b) => *b,
            Value::Object(o) => o.get("value").map_or(true, |x| truthy(Some(x))),
            _ => false,
        },
        _ => truthy(Some(&required["def"])),
    }
}

struct Pb<'a> {
    server: &'a Value,
    vanilla: &'a Value,
    mod_manifest: &'a Value,
    auth: &'a Value,
    launcher_version: &'a Value,
    cfg: &'a Value,
    platform: &'a str,
    arch: &'a str,
    os_release: &'a str,
    app_js_dir: &'a str,
    game_dir: String,
    common_dir: String,
    lib_path: String,
    fml_dir: String,
    ll_dir: String,
    forge_mod_list_file: String,
    temp_native: String,
    using_ll: bool,
    using_fabric: bool,
    ll_path: Option<String>,
}

pub fn build(input: &Value) -> R<Value> {
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    let (cfg, env) = (&input["cfg"], &input["env"]);
    let server = &input["server"];
    let game_dir = path_join_all(&[cfg["instanceDir"].as_str().unwrap_or_default(), text(at(at(server, "rawServer")?, "id")?)?]);
    let common_dir = cfg["commonDir"].as_str().unwrap_or_default().to_string();
    let e = |k: &str| env[k].as_str().unwrap_or_default();
    let mut pb = Pb {
        server,
        vanilla: &input["vanillaManifest"],
        mod_manifest: &input["modManifest"],
        auth: &input["authUser"],
        launcher_version: &input["launcherVersion"],
        cfg,
        platform: e("platform"),
        arch: e("arch"),
        os_release: e("osRelease"),
        app_js_dir: e("appJsDir"),
        lib_path: path_join_all(&[&common_dir, "libraries"]),
        fml_dir: path_join_all(&[&game_dir, "forgeModList.json"]),
        ll_dir: path_join_all(&[&game_dir, "liteloaderModList.json"]),
        forge_mod_list_file: path_join_all(&[&game_dir, "forgeMods.list"]),
        game_dir,
        common_dir,
        temp_native: s("tempNativePath"),
        using_ll: false,
        using_fabric: false,
        ll_path: None,
    };
    fs::create_dir_all(&pb.game_dir).map_err(|e| e.to_string())?;
    pb.setup_lite_loader()?;
    pb.using_fabric = pb.modules()?.iter().any(|m| m.ty() == "Fabric");
    let mod_obj = pb.resolve_mod_configuration(Some(&cfg["modConfig"]), pb.modules()?)?;
    let (f_mods, l_mods) = mod_obj;

    // Mod list below 1.13 (Fabric only supports 1.14+)
    if !pb.at_least("1.13")? {
        pb.construct_json_mod_list("forge", &f_mods)?;
        if pb.using_ll {
            pb.construct_json_mod_list("liteloader", &l_mods)?;
        }
    }
    let uber: Vec<&Module> = f_mods.iter().chain(l_mods.iter()).collect();
    let mut args = pb.construct_jvm_arguments(&uber)?;
    if pb.at_least("1.13")? {
        args.extend(pb.construct_mod_list(&f_mods)?);
    }
    Ok(Value::Array(args))
}

impl<'a> Pb<'a> {
    fn modules(&self) -> R<Vec<Module<'a>>> {
        match at(self.server, "modules")? {
            Value::Array(a) => Ok(a.iter().map(Module).collect()),
            _ => Err(TE.into()),
        }
    }

    fn mc_version(&self) -> R<&'a str> {
        text(at(at(self.server, "rawServer")?, "minecraftVersion")?)
    }

    fn at_least(&self, v: &str) -> R<bool> {
        Ok(mc_version_at_least(v, self.mc_version()?))
    }

    fn sep(&self) -> &'static str {
        if self.platform == "win32" { ";" } else { ":" }
    }

    fn setup_lite_loader(&mut self) -> R<()> {
        for ll in self.modules()? {
            if ll.ty() != "LiteLoader" {
                continue;
            }
            let usable = if !truthy(Some(&ll.required()["value"])) {
                is_mod_enabled(at(&self.cfg["modConfig"], &ll.versionless()?)?.into(), ll.required())
            } else {
                true
            };
            if usable && std::path::Path::new(ll.path()).exists() {
                self.using_ll = true;
                self.ll_path = Some(ll.path().to_string());
            }
        }
        Ok(())
    }

    /// `modCfg` is `undefined` when `None`: indexing it throws.
    fn resolve_mod_configuration(&self, mod_cfg: Option<&Value>, mdls: Vec<Module<'a>>) -> R<(Vec<Module<'a>>, Vec<Module<'a>>)> {
        let (mut f, mut l) = (vec![], vec![]);
        for mdl in mdls {
            let ty = mdl.ty();
            if !matches!(ty, "ForgeMod" | "LiteMod" | "LiteLoader" | "FabricMod") {
                continue;
            }
            let o = !truthy(Some(&mdl.required()["value"]));
            let id = mdl.versionless()?;
            let entry = at(mod_cfg.ok_or(TE)?, &id)?;
            let e = is_mod_enabled(Some(entry).filter(|v| !v.is_null()), mdl.required());
            if !o || e {
                let subs = mdl.subs();
                if !subs.is_empty() {
                    let sub_cfg = at(entry, "mods")?;
                    let (sf, sl) = self.resolve_mod_configuration(Some(sub_cfg).filter(|v| !v.is_null()), subs)?;
                    f.extend(sf);
                    l.extend(sl);
                    if ty == "LiteLoader" {
                        continue;
                    }
                }
                if ty == "ForgeMod" || ty == "FabricMod" { f.push(mdl) } else { l.push(mdl) }
            }
        }
        Ok((f, l))
    }

    /// `Number(modManifest.id.split("-")[0].split(".")[1]) <= 9`
    fn lte_minor_9(&self) -> R<bool> {
        let id = text(at(self.mod_manifest, "id")?)?;
        let minor = id.split('-').next().unwrap_or("").split('.').nth(1);
        Ok(minor.and_then(js_number).map_or(false, |n| n <= 9.0)) // undefined -> NaN
    }

    fn requires_absolute(&self) -> bool {
        // Any throw in the original falls through to `true`.
        let r = (|| -> R<Option<bool>> {
            if self.lte_minor_9()? {
                return Ok(Some(false));
            }
            let id = text(at(self.mod_manifest, "id")?)?;
            let ver = id.split('-').nth(2).ok_or(TE)?;
            let min = [14.0, 23.0, 3.0, 2655.0];
            for (i, p) in ver.split('.').enumerate() {
                let parsed = js_parse_int(&json!(p));
                match (parsed, min.get(i)) {
                    (Some(p), Some(m)) if p < *m => return Ok(Some(false)),
                    (Some(p), Some(m)) if p > *m => return Ok(Some(true)),
                    _ => {}
                }
            }
            Ok(None)
        })();
        r.ok().flatten().unwrap_or(true)
    }

    fn construct_json_mod_list(&self, ty: &str, mods: &[Module]) -> R<()> {
        let forge = ty == "forge";
        let root = path_join_all(&[&self.common_dir, "modstore"]);
        let ids = mods.iter().map(|m| if forge { m.extensionless() } else { m.identifier() }).collect::<R<Vec<_>>>()?;
        let list = json!({ "repositoryRoot": format!("{}{root}", if forge && self.requires_absolute() { "absolute:" } else { "" }), "modRef": ids });
        // JSON.stringify(modList, null, 4)
        let mut buf = vec![];
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        serde::Serialize::serialize(&list, &mut serde_json::Serializer::with_formatter(&mut buf, fmt)).map_err(|e| e.to_string())?;
        fs::write(if forge { &self.fml_dir } else { &self.ll_dir }, buf).map_err(|e| e.to_string())
    }

    fn construct_mod_list(&self, mods: &[Module]) -> R<Vec<Value>> {
        let lines = mods.iter().map(|m| if self.using_fabric { Ok(m.path().to_string()) } else { m.extensionless() }).collect::<R<Vec<_>>>()?;
        let buf = lines.join("\n");
        if buf.is_empty() {
            return Ok(vec![]);
        }
        fs::write(&self.forge_mod_list_file, buf).map_err(|e| e.to_string())?;
        let f = &self.forge_mod_list_file;
        Ok(if self.using_fabric {
            vec![json!("--fabric.addMods"), json!(format!("@{f}"))]
        } else {
            vec![json!("--fml.mavenRoots"), json!(path_join_all(&["..", "..", "common", "modstore"])), json!("--fml.modLists"), json!(f)]
        })
    }

    fn process_auto_connect(&self, args: &mut Vec<Value>) -> R<()> {
        let raw = at(self.server, "rawServer")?;
        if truthy(Some(&self.cfg["autoConnect"])) && truthy(raw.get("autoconnect")) {
            let (host, port) = (&self.server["hostname"], &self.server["port"]);
            if self.at_least("1.20")? {
                args.extend([json!("--quickPlayMultiplayer"), json!(format!("{}:{}", text(host)?, crate::config::js_to_string(port)))]);
            } else {
                args.extend([json!("--server"), host.clone(), json!("--port"), port.clone()]);
            }
        }
        Ok(())
    }

    fn construct_jvm_arguments(&self, mods: &[&Module]) -> R<Vec<Value>> {
        if self.at_least("1.13")? { self.jvm113(mods) } else { self.jvm112(mods) }
    }

    /// The `-Xdock`, `-Xmx`, `-Xms` and user options shared by both versions.
    fn java_arguments(&self, args: &mut Vec<Value>) {
        if self.platform == "darwin" {
            args.push(json!("-Xdock:name=RedLauncher"));
            args.push(json!(format!("-Xdock:icon={}", path_join_all(&[self.app_js_dir, "..", "images", "minecraft.icns"]))));
        }
        args.push(json!(format!("-Xmx{}", crate::config::js_to_string(&self.cfg["maxRAM"]))));
        args.push(json!(format!("-Xms{}", crate::config::js_to_string(&self.cfg["minRAM"]))));
        concat(args, &self.cfg["jvmOptions"]);
    }

    fn jvm112(&self, mods: &[&Module]) -> R<Vec<Value>> {
        let mut args = vec![json!("-cp"), json!(self.classpath_arg(mods)?.join(self.sep()))];
        self.java_arguments(&mut args);
        args.push(json!(format!("-Djava.library.path={}", self.temp_native)));
        args.push(self.mod_manifest["mainClass"].clone());
        args.extend(self.resolve_forge_args()?);
        Ok(args)
    }

    /// The value of a `${identifier}` placeholder shared by 1.13+ and `minecraftArguments`.
    fn placeholder(&self, id: &str) -> R<Value> {
        let a = self.auth;
        Ok(match id {
            "auth_player_name" => json!(js_trim(text(at(a, "displayName")?)?)),
            "version_name" => at(at(self.server, "rawServer")?, "id")?.clone(),
            "game_directory" => json!(self.game_dir),
            "assets_root" => json!(path_join_all(&[&self.common_dir, "assets"])),
            "assets_index_name" => at(self.vanilla, "assets")?.clone(),
            "auth_uuid" => json!(js_trim(text(at(a, "uuid")?)?)),
            "auth_access_token" => at(a, "accessToken")?.clone(),
            "user_type" => json!(if at(a, "type")?.as_str() == Some("microsoft") { "msa" } else { "mojang" }),
            "version_type" => at(self.vanilla, "type")?.clone(),
            _ => Value::Null,
        })
    }

    fn jvm113(&self, mods: &[&Module]) -> R<Vec<Value>> {
        let mut args: Vec<Value> = match at(at(self.vanilla, "arguments")?, "jvm")? {
            Value::Array(a) => a.clone(),
            _ => return Err(TE.into()),
        };
        let mod_args = at(self.mod_manifest, "arguments")?;
        if let Value::Array(jvm) = at(mod_args, "jvm")? {
            for a in jvm {
                args.push(json!(text(a)?.replace("${library_directory}", &self.lib_path).replace("${classpath_separator}", self.sep()).replace("${version_name}", text(at(self.mod_manifest, "id")?)?)));
            }
        }
        self.java_arguments(&mut args);
        args.push(self.mod_manifest["mainClass"].clone());
        concat(&mut args, at(at(self.vanilla, "arguments")?, "game")?);

        let mut i = 0;
        while i < args.len() {
            match args[i].clone() {
                Value::Null => return Err(TE.into()), // null.rules
                Value::Object(mut o) if !o.get("rules").map_or(true, Value::is_null) => {
                    let rules = o["rules"].as_array().cloned().ok_or(TE)?;
                    let mut checksum = 0;
                    for rule in &rules {
                        if !at(rule, "os")?.is_null() {
                            let os = &rule["os"];
                            let version_ok = match os.get("version").filter(|v| !v.is_null()) {
                                None => true,
                                // ponytail: a pattern the regex crate rejects (lookahead, backreference) counts as no match, not a launch failure.
                                Some(v) => Regex::new(text(v)?).is_ok_and(|r| r.is_match(self.os_release)),
                            };
                            let allow = rule["action"].as_str() == Some("allow");
                            if os["name"].as_str() == Some(get_mojang_os(self.platform)) && version_ok {
                                checksum += allow as usize;
                            } else {
                                checksum += (rule["action"].as_str() == Some("disallow")) as usize;
                            }
                        } else if !rule["features"].is_null() && rule["features"]["has_custom_resolution"] == json!(true) {
                            if truthy(Some(&self.cfg["fullscreen"])) {
                                o.insert("value".into(), json!(["--fullscreen", "true"]));
                            }
                            checksum += 1;
                        }
                    }
                    if checksum == rules.len() {
                        match o.get("value") {
                            Some(Value::String(_)) => args[i] = o["value"].clone(),
                            Some(Value::Array(v)) => {
                                args.splice(i..=i, v.clone());
                            }
                            _ => return Err(TE.into()), // the original would loop forever or throw
                        }
                        continue; // reprocess the resolved value
                    }
                    args[i] = Value::Null;
                }
                Value::String(s) => {
                    if let Some(c) = arg_discovery().captures(&s) {
                        let replace = |v: &str| arg_discovery().replace(&s, NoExpand(v)).into_owned();
                        let val = match &c[1] {
                            "resolution_width" => self.cfg["width"].clone(),
                            "resolution_height" => self.cfg["height"].clone(),
                            "natives_directory" => json!(replace(&self.temp_native)),
                            "launcher_name" => json!(replace("RedLauncher")),
                            "launcher_version" => json!(replace(&crate::config::js_to_string(self.launcher_version))),
                            "classpath" => json!(self.classpath_arg(mods)?.join(self.sep())),
                            other => self.placeholder(other)?,
                        };
                        if !val.is_null() {
                            args[i] = val;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }

        self.process_auto_connect(&mut args)?;
        concat(&mut args, at(mod_args, "game")?);
        args.retain(|a| !a.is_null());
        Ok(args)
    }

    fn resolve_forge_args(&self) -> R<Vec<Value>> {
        let mut mc: Vec<Value> = text(at(self.mod_manifest, "minecraftArguments")?)?.split(' ').map(|s| json!(s)).collect();
        for a in mc.iter_mut() {
            let s = a.as_str().unwrap_or_default().to_string();
            if let Some(c) = arg_discovery().captures(&s) {
                let val = if &c[1] == "user_properties" { json!("{}") } else { self.placeholder(&c[1])? }; // 1.8.9 and below
                if !val.is_null() {
                    *a = val;
                }
            }
        }
        self.process_auto_connect(&mut mc)?;
        if truthy(Some(&self.cfg["fullscreen"])) {
            mc.extend([json!("--fullscreen"), json!(true)]);
        } else {
            mc.extend([json!("--width"), self.cfg["width"].clone(), json!("--height"), self.cfg["height"].clone()]);
        }
        mc.push(json!("--modListFile"));
        mc.push(if self.lte_minor_9()? { json!(self.fml_dir.rsplit('/').next().unwrap_or_default()) } else { json!(format!("absolute:{}", self.fml_dir)) });
        if self.using_ll {
            mc.extend([json!("--modRepo"), json!(self.ll_dir)]);
            mc.splice(0..0, [json!("--tweakClass"), json!("com.mumfrey.liteloader.launch.LiteLoaderTweaker")]);
        }
        Ok(mc)
    }

    fn classpath_arg(&self, mods: &[&Module]) -> R<Vec<String>> {
        let mut cp: Vec<String> = vec![];
        if !self.at_least("1.17")? || self.at_least("1.21")? || self.using_fabric {
            // Must not be on the classpath for Forge 1.17+, must be for (Neo)Forge 1.21.
            let v = text(at(self.vanilla, "id")?)?;
            cp.push(path_join_all(&[&self.common_dir, "versions", v, &format!("{v}.jar")]));
        }
        if self.using_ll {
            cp.extend(self.ll_path.clone());
        }
        let mut libs = self.resolve_mojang_libraries()?;
        // Server libs with the same maven identifier override the Mojang ones (insert keeps the position).
        for (k, v) in self.resolve_server_libraries(mods)?.0 {
            libs.put(k, v);
        }
        cp.extend(libs.0.into_iter().map(|(_, v)| v));
        // Entries end at their first ".jar".
        Ok(cp.into_iter().map(|e| match e.find(".jar") { Some(i) if i + 4 != e.len() => e[..i + 4].to_string(), _ => e }).collect())
    }

    fn resolve_mojang_libraries(&self) -> R<Libs> {
        static NATIVES: OnceLock<Regex> = OnceLock::new();
        let natives_re = NATIVES.get_or_init(|| Regex::new(r".+:natives-([^-]+)(?:-(.+))?").unwrap());
        let mut libs = Libs::new();
        let libs_json = match at(self.vanilla, "libraries")? {
            Value::Array(a) => a,
            _ => return Err(TE.into()),
        };
        fs::create_dir_all(&self.temp_native).map_err(|e| e.to_string())?;
        for lib in libs_json {
            if !is_library_compatible(at(lib, "rules")?, &lib["natives"], self.platform)? {
                continue;
            }
            let excl = |d: &[&str]| -> Vec<String> {
                lib["extract"]["exclude"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_else(|| d.iter().map(|s| s.to_string()).collect())
            };
            let name = text(at(lib, "name")?)?;
            if !lib["natives"].is_null() {
                // Pre-1.19 has a natives object.
                let classifier = text(at(&lib["natives"], get_mojang_os(self.platform))?)?.replace("${arch}", &self.arch.replacen('x', "", 1));
                let artifact = at(at(at(lib, "downloads")?, "classifiers")?, &classifier)?;
                self.extract_natives(text(at(artifact, "path")?)?, &excl(&["META-INF/"]), false)?;
            } else if name.contains("natives-") {
                // 1.19+ logic
                let c = natives_re.captures(name).ok_or(TE)?;
                if c.get(2).map_or("x64", |m| m.as_str()) != self.arch {
                    continue;
                }
                let artifact = at(at(lib, "downloads")?, "artifact")?;
                self.extract_natives(text(at(artifact, "path")?)?, &excl(&["META-INF/", ".git", ".sha1"]), true)?;
                // Deviation from the original: 26.x manifests put the natives in `${natives_directory}/<sub>` and the
                // game unpacks them itself from the classpath (LWJGL: "add the JAR ... to the classpath").
                if self.vanilla["arguments"].to_string().contains("${natives_directory}/") {
                    libs.put(name.into(), path_join_all(&[&self.lib_path, text(at(artifact, "path")?)?]));
                }
            } else {
                let artifact = at(at(lib, "downloads")?, "artifact")?;
                let id = &name[..name.rfind(':').unwrap_or(name.len())];
                libs.put(id.into(), path_join_all(&[&self.lib_path, text(at(artifact, "path")?)?]));
            }
        }
        Ok(libs)
    }

    /// Unzip a native library into the temp natives directory. As in the original, a failed write
    /// of one file is not an error (it was only logged), a missing or broken zip is.
    fn extract_natives(&self, rel: &str, exclude: &[String], flat: bool) -> R<()> {
        let to = path_join_all(&[&self.lib_path, rel]);
        let mut zip = zip::ZipArchive::new(fs::File::open(&to).map_err(|e| format!("{to}: {e}"))?).map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            let Ok(name) = f.name().map(|n| n.into_owned()) else { continue };
            // ponytail: also skips `..` entries (zip slip); the original would let path.join escape.
            if name.ends_with('/') || exclude.iter().any(|x| name.contains(x.as_str())) || name.split('/').any(|p| p == "..") {
                continue;
            }
            let target = if flat && name.contains('/') { &name[name.rfind('/').unwrap_or(0)..] } else { &name };
            let mut data = vec![];
            f.read_to_end(&mut data).map_err(|e| e.to_string())?;
            let _ = fs::write(path_join_all(&[&self.temp_native, target]), data);
        }
        Ok(())
    }

    fn resolve_server_libraries(&self, _mods: &[&Module]) -> R<Libs> {
        // ponytail: the original's loop over `mods` tests `mods.sub_modules`, which an array never has: dead.
        let mut libs = Libs::new();
        for mdl in self.modules()? {
            if matches!(mdl.ty(), "ForgeHosted" | "Fabric" | "Library") {
                libs.put(mdl.versionless()?, mdl.path().to_string());
                for (k, v) in module_libraries(&mdl)?.0 {
                    libs.put(k, v);
                }
            }
        }
        Ok(libs)
    }
}

/// A JS object of `id -> path`: overwriting a key keeps its position.
struct Libs(Vec<(String, String)>);

impl Libs {
    fn new() -> Self {
        Libs(vec![])
    }
    fn put(&mut self, k: String, v: String) {
        match self.0.iter_mut().find(|(x, _)| *x == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k, v)),
        }
    }
}

/// `_resolveModuleLibraries`: the libraries of the sub modules, recursively.
fn module_libraries(mdl: &Module) -> R<Libs> {
    let mut libs = Libs::new();
    for sm in mdl.subs() {
        if sm.ty() == "Library" && sm.0["rawModule"].get("classpath").filter(|v| !v.is_null()).map_or(true, |v| truthy(Some(v))) {
            libs.put(sm.versionless()?, sm.path().to_string());
        }
        for (k, v) in module_libraries(&sm)?.0 {
            libs.put(k, v);
        }
    }
    Ok(libs)
}

// ---- spawning ----------------------------------------------------------------------------------

/// The game process's output and exit, queued for the renderer (`drain`), like `dl::api::State`.
// A new `build` supersedes the previous game: its output is dropped and its poller gets a close.
#[derive(Default)]
pub struct State {
    queue: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    cur: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Set at startup; used to tell the renderer there is output to `drain` (no polling).
    pub app: std::sync::Arc<std::sync::OnceLock<tauri::AppHandle>>,
}

fn ping(app: &std::sync::OnceLock<tauri::AppHandle>, id: u64) {
    use tauri::Emitter;
    if let Some(a) = app.get() {
        let _ = a.emit("game-output", id);
    }
}

fn temp_native_path(folder: &str) -> String {
    use sha1::{Digest, Sha1};
    let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
    let hex: String = Sha1::digest(seed.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    path_join_all(&[&std::env::temp_dir().to_string_lossy(), folder, &hex])
}

/// `os.release()`; on Windows Node reports `10.0.<build>`.
fn os_release(platform: &str) -> String {
    let k = sysinfo::System::kernel_version().unwrap_or_default();
    if platform == "win32" { format!("10.0.{k}") } else { k }
}

/// `build` (the renderer's `new ProcessBuilder(...).build()`): the input is the one of [`build`]
/// plus `cfg.{tempNativeFolder, javaExecutable, detached}`; `env` and `tempNativePath` are filled here.
/// `drain` returns the queued (the renderer calls it on each `game-output` event) `{stream, data}` and `{close: code}` events.
pub fn call(st: &State, op: &str, a: &[Value], platform: &str, arch: &str, app_js_dir: &str) -> R<Option<Value>> {
    match op {
        "drain" if a.first().and_then(Value::as_u64) != Some(st.cur.load(Ordering::SeqCst)) => Ok(Some(json!([{ "close": null }]))),
        "drain" => Ok(Some(Value::Array(std::mem::take(&mut *st.queue.lock().map_err(|e| e.to_string())?)))),
        "build" => {
            let mut input = a.first().cloned().ok_or(TE)?;
            input["tempNativePath"] = json!(temp_native_path(input["cfg"]["tempNativeFolder"].as_str().unwrap_or_default()));
            input["env"] = json!({ "platform": platform, "arch": arch, "osRelease": os_release(platform), "appJsDir": app_js_dir });
            let temp = input["tempNativePath"].as_str().unwrap_or_default().to_string();
            let spawned = build(&input).and_then(|args| spawn(st, &input, &args));
            if spawned.is_err() {
                let _ = fs::remove_dir_all(temp); // extracted natives of a launch that never started
            }
            spawned.map(|id| Some(json!(id)))
        }
        other => Err(format!("unknown processbuilder op {other}")),
    }
}

fn spawn(st: &State, input: &Value, args: &Value) -> R<u64> {
    use std::process::{Command, Stdio};
    let cfg = &input["cfg"];
    let game_dir = path_join_all(&[cfg["instanceDir"].as_str().unwrap_or_default(), input["server"]["rawServer"]["id"].as_str().unwrap_or_default()]);
    let mut cmd = Command::new(cfg["javaExecutable"].as_str().ok_or("No Java executable is configured for this server.")?);
    cmd.args(args.as_array().into_iter().flatten().map(crate::config::js_to_string)).current_dir(game_dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if truthy(Some(&cfg["detached"])) {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0008); // DETACHED_PROCESS
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let id = st.cur.fetch_add(1, Ordering::SeqCst) + 1;
    st.queue.lock().map_err(|e| e.to_string())?.clear();
    ping(&st.app, id - 1); // the superseded game's listener drains its close
    let pump = |mut r: Box<dyn Read + Send>, stream: &'static str| {
        let (q, cur, app) = (st.queue.clone(), st.cur.clone(), st.app.clone());
        std::thread::spawn(move || {
            let (mut buf, mut pending) = ([0u8; 8192], Vec::new());
            while let Ok(n @ 1..) = r.read(&mut buf) {
                pending.extend_from_slice(&buf[..n]);
                // keep a character split across reads (an incomplete tail) for the next one, like setEncoding('utf8')
                let keep = match std::str::from_utf8(&pending) {
                    Err(e) if e.error_len().is_none() => pending.len() - e.valid_up_to(),
                    _ => 0,
                };
                let tail = pending.split_off(pending.len() - keep);
                if let Some(mut q) = q.lock().ok().filter(|_| cur.load(Ordering::SeqCst) == id) {
                    q.push(json!({ "stream": stream, "data": String::from_utf8_lossy(&pending) }));
                    drop(q);
                    ping(&app, id);
                }
                pending = tail;
            }
        })
    };
    let readers = [pump(Box::new(child.stdout.take().ok_or(TE)?), "stdout"), pump(Box::new(child.stderr.take().ok_or(TE)?), "stderr")];
    let (q, cur, app, temp) = (st.queue.clone(), st.cur.clone(), st.app.clone(), input["tempNativePath"].as_str().unwrap_or_default().to_string());
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        readers.into_iter().for_each(|r| drop(r.join()));
        let _ = fs::remove_dir_all(temp);
        if let Some(mut q) = q.lock().ok().filter(|_| cur.load(Ordering::SeqCst) == id) {
            q.push(json!({ "close": code }));
            drop(q);
            ping(&app, id);
        }
    });
    Ok(id)
}
