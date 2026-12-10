//! Renders `app/app.html` (and its includes) to static HTML in `../web` for the Tauri webview.
//! Template syntax: `{{lang.id}}` (raw), `{{&lang.id}}` (escaped), `{{>file}}` (include),
//! `{{#if id id ...}}...{{/if}}` (kept when any listed lang string is non-empty).
#[allow(dead_code)]
#[path = "src/lang.rs"]
mod lang;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;

struct Ctx<'a> {
    app: &'a Path,
    lang: &'a lang::Lang,
    ph: HashMap<String, String>,
}

fn lang_text(ctx: &Ctx, id: &str) -> R<String> {
    let r = ctx.lang.query_ejs(id, Some(&ctx.ph)).map_err(|e| format!("lang({id}): {e:?}"))?;
    Ok(r.unwrap_or_default())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&#34;").replace('\'', "&#39;")
}

fn render(ctx: &Ctx, mut src: &str, out: &mut String) -> R<()> {
    while let Some(a) = src.find("{{") {
        out.push_str(&src[..a]);
        let b = src[a..].find("}}").ok_or("unclosed {{")? + a;
        let tag = &src[a + 2..b];
        src = &src[b + 2..];
        if let Some(ids) = tag.strip_prefix("#if ") {
            // find the matching {{/if}}
            let (mut depth, mut at) = (1, 0);
            while depth > 0 {
                let open = src[at..].find("{{#if ").map(|i| i + at);
                let close = src[at..].find("{{/if}}").map(|i| i + at).ok_or("unclosed {{#if}}")?;
                match open {
                    Some(o) if o < close => { depth += 1; at = o + 6; }
                    _ => { depth -= 1; at = close + 7; if depth == 0 { at = close; } }
                }
            }
            let mut any = false;
            for id in ids.split_whitespace() {
                any |= !lang_text(ctx, id)?.is_empty();
            }
            if any {
                render(ctx, &src[..at], out)?;
            }
            src = &src[at + 7..];
        } else if let Some(f) = tag.strip_prefix('>') {
            let name = format!("{f}.html");
            let inc = fs::read_to_string(ctx.app.join(&name)).map_err(|e| format!("{name}: {e}"))?;
            render(ctx, &inc, out)?;
        } else if let Some(id) = tag.strip_prefix('&') {
            out.push_str(&escape(&lang_text(ctx, id)?));
        } else {
            out.push_str(&lang_text(ctx, tag)?);
        }
    }
    out.push_str(src);
    Ok(())
}

// ---- web/ assembly ----

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() { copy_dir(&e.path(), &dest)? } else { fs::copy(e.path(), dest).map(|_| ())? }
    }
    Ok(())
}

fn build_web(root: &Path) -> R<()> {
    let (app, out) = (root.join("app"), root.join("web"));
    let lang = lang::Lang::setup().map_err(|e| format!("lang: {e:?}"))?;
    let backgrounds = fs::read_dir(app.join("assets/images/backgrounds")).map_err(|e| e.to_string())?.count();
    let ph = HashMap::from([
        ("pathSuffix".to_string(), if cfg!(windows) { "bin\\javaw.exe" } else { "bin/java" }.to_string()),
        ("appName".to_string(), lang.query_ejs("app.title", None).map_err(|e| format!("{e:?}"))?.unwrap_or_default()),
    ]);
    let ctx = Ctx { app: &app, lang: &lang, ph };
    let mut html = String::new();
    render(&ctx, &fs::read_to_string(app.join("app.html")).map_err(|e| e.to_string())?, &mut html)?;

    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;

    // The Electron page loads uicore.js and uibinder.js directly. Under Tauri they need the shim's
    // `require` first, so the shim loads them in order.
    let (a, b) = ("<script src=\"./assets/js/scripts/uicore.js\"></script>", "<script src=\"./assets/js/scripts/uibinder.js\"></script>");
    let start = html.find(a).ok_or("app.html script tags changed; update build.rs")?;
    let after = html[start + a.len()..].trim_start();
    if !after.starts_with(b) {
        return Err("app.html script tags changed; update build.rs".into());
    }
    let end = html.len() - after.len() + b.len();
    let scripts = [
        "./vendor/helios-distribution-types/type.js", "./vendor/helios-distribution-types/java.js", "./vendor/helios-distribution-types/system.js",
        "./vendor/jquery.js", "./assets/js/rl.js",
        "./assets/js/scripts/uicore.js", "./assets/js/scripts/uibinder.js",
    ]
    .map(|s| format!("<script src=\"{s}\"></script>"))
    .join("\n    ");
    let mut page = format!("{}{}{}", &html[..start], scripts, &html[end..]);

    page = page.replacen("<body ", &format!("<body data-bg-count=\"{backgrounds}\" "), 1);
    fs::write(out.join("index.html"), page).map_err(|e| e.to_string())?;

    let io = |e: std::io::Error| e.to_string();
    let nm = root.join("node_modules");
    fs::create_dir_all(out.join("vendor/helios-distribution-types")).map_err(io)?;
    fs::copy(nm.join("jquery/dist/jquery.min.js"), out.join("vendor/jquery.js")).map_err(|e| format!("jquery (run npm ci): {e}"))?;
    copy_dir(&app.join("assets"), &out.join("assets")).map_err(io)?;

    // helios-distribution-types' spec files are plain CommonJS with no requires: served as scripts, wrapped
    // in a function scope that fills `window.rlTypes` (a bare `var Type` would become a global and clash
    // with `const { Type } = require(...)` in the renderer scripts).
    for f in ["type", "java", "system"] {
        let src = fs::read_to_string(nm.join(format!("helios-distribution-types/build/spec/{f}.js"))).map_err(|e| format!("{f}.js (run npm ci): {e}"))?;
        fs::write(out.join(format!("vendor/helios-distribution-types/{f}.js")), format!("window.rlTypes = window.rlTypes || {{}};\n(function (exports) {{\n{src}\n}})(window.rlTypes);\n")).map_err(io)?;
    }

    Ok(())
}

fn main() {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for p in ["../app", "../node_modules/jquery/dist/jquery.min.js", "../node_modules/helios-distribution-types/build/spec", "build.rs", "src/lang.rs"] {
        println!("cargo:rerun-if-changed={p}");
    }
    if let Err(e) = build_web(&root) {
        panic!("rendering web/ failed: {e}");
    }
    tauri_build::build()
}
