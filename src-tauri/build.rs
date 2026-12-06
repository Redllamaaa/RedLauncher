//! Renders `app/app.ejs` (and its includes) to static HTML in `../web` for the Tauri webview, replacing
//! the former `scripts/render-views.js` (ejs-electron is gone). Only the EJS subset the templates use
//! is supported: `<%- %>`, `<%= %>`, `include('x')`, `lang(id[, {..}])`, `if/else`, `process.platform`,
//! `bkid`, strings, template literals, `+`, `===`, `!=`, `?:` and object literals.
#[allow(dead_code)]
#[path = "src/lang.rs"]
mod lang;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

// ---- values and expressions ----

type R<T> = Result<T, String>;

struct Ctx<'a> {
    app: &'a Path,
    lang: &'a lang::Lang,
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    }
}

enum Val {
    S(String),
    B(bool),
    Obj(HashMap<String, String>),
}

impl Val {
    fn text(&self) -> String {
        match self {
            Val::S(s) => s.clone(),
            Val::B(b) => b.to_string(),
            Val::Obj(_) => "[object Object]".into(),
        }
    }
    fn truthy(&self) -> bool {
        match self {
            Val::S(s) => !s.is_empty() && s != "0",
            Val::B(b) => *b,
            Val::Obj(_) => true,
        }
    }
}

struct P<'a> {
    c: Vec<char>,
    i: usize,
    ctx: &'a Ctx<'a>,
}

impl<'a> P<'a> {
    fn new(src: &str, ctx: &'a Ctx<'a>) -> Self {
        P { c: src.chars().collect(), i: 0, ctx }
    }
    fn ws(&mut self) {
        while self.c.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        self.ws();
        let n = s.chars().count();
        if self.c.len() >= self.i + n && self.c[self.i..self.i + n].iter().copied().eq(s.chars()) {
            self.i += n;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if self.eat(s) { Ok(()) } else { Err(format!("expected `{s}` at {} in `{}`", self.i, self.c.iter().collect::<String>())) }
    }
    fn expr(&mut self) -> R<Val> {
        let cond = self.cmp()?;
        if self.eat("?") {
            let (a, b);
            a = self.expr()?;
            self.expect(":")?;
            b = self.expr()?;
            return Ok(if cond.truthy() { a } else { b });
        }
        Ok(cond)
    }
    fn cmp(&mut self) -> R<Val> {
        let l = self.add()?;
        for (op, eq) in [("===", true), ("!==", false), ("!=", false), ("==", true)] {
            if self.eat(op) {
                let r = self.add()?;
                return Ok(Val::B((l.text() == r.text()) == eq));
            }
        }
        Ok(l)
    }
    fn add(&mut self) -> R<Val> {
        let mut l = self.primary()?;
        while self.eat("+") {
            let r = self.primary()?;
            l = Val::S(l.text() + &r.text());
        }
        Ok(l)
    }
    fn quoted(&mut self, q: char) -> R<String> {
        let mut s = String::new();
        loop {
            let c = *self.c.get(self.i).ok_or("unterminated string")?;
            self.i += 1;
            match c {
                c if c == q => return Ok(s),
                '\\' => {
                    let n = *self.c.get(self.i).ok_or("bad escape")?;
                    self.i += 1;
                    s.push(match n { 'n' => '\n', 't' => '\t', o => o });
                }
                c => s.push(c),
            }
        }
    }
    fn template(&mut self) -> R<String> {
        let mut s = String::new();
        loop {
            let c = *self.c.get(self.i).ok_or("unterminated template")?;
            self.i += 1;
            match c {
                '`' => return Ok(s),
                '$' if self.c.get(self.i) == Some(&'{') => {
                    self.i += 1;
                    s += &self.expr()?.text();
                    self.expect("}")?;
                }
                '\\' => {
                    let n = *self.c.get(self.i).ok_or("bad escape")?;
                    self.i += 1;
                    s.push(match n { 'n' => '\n', o => o });
                }
                c => s.push(c),
            }
        }
    }
    fn ident(&mut self) -> String {
        self.ws();
        let st = self.i;
        while self.c.get(self.i).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '.') {
            self.i += 1;
        }
        self.c[st..self.i].iter().collect()
    }
    fn primary(&mut self) -> R<Val> {
        self.ws();
        match self.c.get(self.i).copied() {
            Some(q @ ('\'' | '"')) => {
                self.i += 1;
                Ok(Val::S(self.quoted(q)?))
            }
            Some('`') => {
                self.i += 1;
                Ok(Val::S(self.template()?))
            }
            Some('(') => {
                self.i += 1;
                let v = self.expr()?;
                self.expect(")")?;
                Ok(v)
            }
            Some('{') => {
                self.i += 1;
                let mut m = HashMap::new();
                while !self.eat("}") {
                    self.ws();
                    let k = match self.c.get(self.i).copied() {
                        Some(q @ ('\'' | '"')) => {
                            self.i += 1;
                            self.quoted(q)?
                        }
                        _ => self.ident(),
                    };
                    self.expect(":")?;
                    m.insert(k, self.expr()?.text());
                    self.eat(",");
                }
                Ok(Val::Obj(m))
            }
            Some(c) if c.is_ascii_digit() => Ok(Val::S(self.ident())),
            Some(_) => {
                let name = self.ident();
                if self.eat("(") {
                    let mut args = vec![];
                    while !self.eat(")") {
                        args.push(self.expr()?);
                        self.eat(",");
                    }
                    return self.call(&name, args);
                }
                match name.as_str() {
                    "bkid" => Ok(Val::S("0".into())),
                    "process.platform" => Ok(Val::S(platform().into())),
                    other => Err(format!("unknown identifier `{other}`")),
                }
            }
            None => Err("unexpected end of expression".into()),
        }
    }
    fn call(&mut self, name: &str, args: Vec<Val>) -> R<Val> {
        match (name, args.as_slice()) {
            ("lang", [id, rest @ ..]) => {
                let ph = match rest.first() {
                    Some(Val::Obj(m)) => Some(m),
                    _ => None,
                };
                let id = id.text();
                let r = self.ctx.lang.query_ejs(&id, ph).map_err(|e| format!("lang({id}): {e:?}"))?;
                Ok(Val::S(r.unwrap_or_default()))
            }
            ("include", [f]) => Ok(Val::S(render_file(self.ctx, &format!("{}.ejs", f.text()))?)),
            _ => Err(format!("unsupported call `{name}`")),
        }
    }
}

fn eval(ctx: &Ctx, src: &str) -> R<Val> {
    let mut p = P::new(src, ctx);
    let v = p.expr()?;
    p.ws();
    if p.i != p.c.len() {
        return Err(format!("trailing input in `{src}`"));
    }
    Ok(v)
}

// ---- templates ----

enum Node {
    Text(String),
    Out(String, bool),
    If(String, Vec<Node>, Vec<Node>),
}

fn parse(src: &str) -> R<Vec<Node>> {
    // stack of (condition, then-branch, else-branch, in_else); the bottom frame is the document
    let mut stack: Vec<(String, Vec<Node>, Vec<Node>, bool)> = vec![(String::new(), vec![], vec![], false)];
    let push = |stack: &mut Vec<(String, Vec<Node>, Vec<Node>, bool)>, n: Node| {
        let top = stack.last_mut().unwrap();
        if top.3 { top.2.push(n) } else { top.1.push(n) }
    };
    let mut rest = src;
    while let Some(a) = rest.find("<%") {
        if a > 0 {
            push(&mut stack, Node::Text(rest[..a].to_string()));
        }
        let b = rest[a..].find("%>").ok_or("unclosed <%")? + a;
        let tag = &rest[a + 2..b];
        rest = &rest[b + 2..];
        if let Some(e) = tag.strip_prefix('-') {
            push(&mut stack, Node::Out(e.trim().into(), false));
        } else if let Some(e) = tag.strip_prefix('=') {
            push(&mut stack, Node::Out(e.trim().into(), true));
        } else {
            let code = tag.trim();
            if let Some(c) = code.strip_prefix("if").map(str::trim).and_then(|c| c.strip_prefix('(')).and_then(|c| c.strip_suffix('{')).map(str::trim).and_then(|c| c.strip_suffix(')')) {
                stack.push((c.to_string(), vec![], vec![], false));
            } else if code.replace(' ', "") == "}else{" {
                if stack.len() < 2 {
                    return Err("stray else".into());
                }
                stack.last_mut().unwrap().3 = true;
            } else if code == "}" {
                if stack.len() < 2 {
                    return Err("stray }".into());
                }
                let (c, t, e, _) = stack.pop().unwrap();
                push(&mut stack, Node::If(c, t, e));
            } else {
                return Err(format!("unsupported scriptlet `{code}`"));
            }
        }
    }
    if !rest.is_empty() {
        push(&mut stack, Node::Text(rest.to_string()));
    }
    if stack.len() != 1 {
        return Err("unclosed if".into());
    }
    Ok(stack.pop().unwrap().1)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&#34;").replace('\'', "&#39;")
}

fn render(ctx: &Ctx, nodes: &[Node], out: &mut String) -> R<()> {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Out(e, esc) => {
                let t = eval(ctx, e)?.text();
                out.push_str(&if *esc { escape(&t) } else { t });
            }
            Node::If(c, t, e) => render(ctx, if eval(ctx, c)?.truthy() { t } else { e }, out)?,
        }
    }
    Ok(())
}

fn render_file(ctx: &Ctx, name: &str) -> R<String> {
    let src = fs::read_to_string(ctx.app.join(name)).map_err(|e| format!("{name}: {e}"))?;
    let mut out = String::new();
    render(ctx, &parse(&src).map_err(|e| format!("{name}: {e}"))?, &mut out)?;
    Ok(out)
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
    let html = render_file(&Ctx { app: &app, lang: &lang }, "app.ejs")?;

    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;

    // The Electron page loads uicore.js and uibinder.js directly. Under Tauri they need the shim's
    // `require` first, so the shim loads them in order.
    let (a, b) = ("<script src=\"./assets/js/scripts/uicore.js\"></script>", "<script src=\"./assets/js/scripts/uibinder.js\"></script>");
    let start = html.find(a).ok_or("app.ejs script tags changed; update build.rs")?;
    let after = html[start + a.len()..].trim_start();
    if !after.starts_with(b) {
        return Err("app.ejs script tags changed; update build.rs".into());
    }
    let end = html.len() - after.len() + b.len();
    let scripts = [
        "./assets/js/tauri-pre.js",
        "./vendor/helios-distribution-types/type.js", "./vendor/helios-distribution-types/java.js", "./vendor/helios-distribution-types/system.js",
        "./vendor/jquery.js", "./assets/js/tauri-shim.js", "./assets/js/cjs-bundle.js",
        "./assets/js/scripts/uicore.js", "./assets/js/scripts/uibinder.js",
    ]
    .map(|s| format!("<script src=\"{s}\"></script>"))
    .join("\n    ");
    let mut page = format!("{}{}{}", &html[..start], scripts, &html[end..]);

    // Electron used `-webkit-app-region: drag`; Tauri drags from `data-tauri-drag-region` elements.
    for d in [
        "id=\"frameBar\"", "id=\"frameMain\"", "id=\"frameContentWin\"", "id=\"frameTitleDock\"",
        "id=\"frameResizableTop\" class=\"frameDragPadder\"", "class=\"frameResizableVert frameDragPadder\"",
    ] {
        page = page.replace(&format!("<div {d}"), &format!("<div data-tauri-drag-region {d}"));
    }
    page = page.replacen("<body ", &format!("<body data-bg-count=\"{backgrounds}\" "), 1);
    fs::write(out.join("index.html"), page).map_err(|e| e.to_string())?;

    let io = |e: std::io::Error| e.to_string();
    let nm = root.join("node_modules");
    fs::create_dir_all(out.join("vendor/helios-distribution-types")).map_err(io)?;
    fs::copy(nm.join("jquery/dist/jquery.min.js"), out.join("vendor/jquery.js")).map_err(|e| format!("jquery (run npm ci): {e}"))?;
    copy_dir(&app.join("assets"), &out.join("assets")).map_err(io)?;

    // helios-distribution-types' spec files are plain CommonJS with no requires: served as scripts, wrapped
    // in a function scope like Node's module system does (a bare `var Type` would become a global and clash
    // with `const { Type } = require(...)` in the renderer scripts).
    for f in ["type", "java", "system"] {
        let src = fs::read_to_string(nm.join(format!("helios-distribution-types/build/spec/{f}.js"))).map_err(|e| format!("{f}.js (run npm ci): {e}"))?;
        fs::write(out.join(format!("vendor/helios-distribution-types/{f}.js")), format!("(function (exports) {{\n{src}\n}})(window.exports);\n")).map_err(io)?;
    }

    // The app's own CommonJS modules that are not ported yet, wrapped as factories (no eval: the page
    // CSP forbids it). tauri-shim.js runs them on first require().
    let mut bundle = String::new();
    for (name, file) in [("distromanager", "distromanager.js")] {
        let src = fs::read_to_string(app.join("assets/js").join(file)).map_err(io)?;
        bundle += &format!("__rlDefine(\"{name}\", function (exports, require, module, __dirname) {{\n{src}\n}});\n");
    }
    fs::write(out.join("assets/js/cjs-bundle.js"), bundle.trim_end_matches('\n')).map_err(io)?;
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
