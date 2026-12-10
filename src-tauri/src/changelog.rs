//! The launcher's change logs: the notes of the GitHub releases (the same repo the updater reads),
//! newest first, with the markdown rendered to HTML (raw HTML in the notes is escaped, not passed on).
use pulldown_cmark::{html, Event, Options, Parser};
use serde_json::{json, Value};
use std::time::Duration;

const RELEASES_URL: &str = "https://api.github.com/repos/Redllamaaa/RedLauncherOLD/releases?per_page=30";

pub fn render(markdown: &str) -> String {
    // Raw HTML events become plain text, which the HTML writer escapes.
    let events = Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS)
        .map(|e| match e {
            Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
            e => e,
        });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

/// `[{ title, tag, link, author, date (ISO), content (HTML) }]` from the GitHub releases API reply.
pub fn parse(releases: &Value) -> Vec<Value> {
    releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["draft"] != true)
        .map(|r| {
            let tag = r["tag_name"].as_str().unwrap_or_default();
            let name = r["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(tag);
            let body = r["body"].as_str().filter(|b| !b.trim().is_empty()).unwrap_or("_No release notes._");
            json!({
                "title": name,
                "tag": tag,
                "link": r["html_url"],
                "author": r["author"]["login"],
                "date": r["published_at"].as_str().or(r["created_at"].as_str()),
                "content": render(body),
            })
        })
        .collect()
}

const PACK_URL: &str = "https://cdn.redllamaaa.uk/launcher/changelog.md";

/// The modpack's `changelog.md`: every `## <version> [anything]` heading starts an entry (newest first),
/// the markdown under it is the notes. Text before the first heading is ignored.
/// `[{ version, date (the rest of the heading, may be empty), content (HTML) }]`
pub fn parse_pack(md: &str) -> Vec<Value> {
    let mut entries: Vec<(String, String, String)> = vec![];
    for line in md.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            let v = h.split_whitespace().next().unwrap_or_default();
            let date = h.trim_start()[v.len()..].trim_start_matches(|c: char| c == '-' || c.is_whitespace());
            entries.push((v.strip_prefix('v').unwrap_or(v).to_string(), date.trim_end().to_string(), String::new()));
        } else if let Some((_, _, body)) = entries.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    entries.into_iter().map(|(version, date, body)| json!({ "version": version, "date": date, "content": render(&body) })).collect()
}

/// Blocks on the network: call from an async endpoint.
pub fn fetch_pack() -> Result<Vec<Value>, String> {
    let md = agent().get(PACK_URL).header("User-Agent", "RedLauncher").call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    Ok(parse_pack(&md))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into()
}

/// Blocks on the network: call from an async endpoint.
pub fn fetch() -> Result<Vec<Value>, String> {
    let mut res = agent()
        .get(RELEASES_URL)
        .header("User-Agent", "RedLauncher")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    let json: Value = res.body_mut().read_json().map_err(|e| e.to_string())?;
    Ok(parse(&json))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pack_changelog() {
        let out = parse_pack("# Pack\nignored\n\n## v1.0.1 - 2026-12-09\n- <b>x</b>\n- y\n\n## 1.0.0\n- first\n");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["version"], "1.0.1");
        assert_eq!(out[0]["date"], "2026-12-09");
        let c = out[0]["content"].as_str().unwrap();
        assert!(c.contains("<li>y</li>") && c.contains("&lt;b&gt;") && !c.contains("ignored"));
        assert_eq!(out[1]["version"], "1.0.0");
    }

    #[test]
    fn parses_releases_and_escapes_html() {
        let r = json!([
            { "tag_name": "v1.1.0", "name": "", "body": "## New\n- a\n<script>x</script>", "html_url": "u", "author": { "login": "me" }, "published_at": "2026-12-01T00:00:00Z", "draft": false },
            { "tag_name": "v1.0.0", "name": "First", "body": "", "draft": true },
            { "tag_name": "v0.9.0", "name": "Old", "body": null, "created_at": "2026-11-01T00:00:00Z" }
        ]);
        let out = parse(&r);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["title"], "v1.1.0");
        let c = out[0]["content"].as_str().unwrap();
        assert!(c.contains("<h2>New</h2>") && c.contains("<li>a</li>"));
        assert!(!c.contains("<script>") && c.contains("&lt;script&gt;"));
        assert_eq!(out[1]["date"], "2026-11-01T00:00:00Z");
        assert!(out[1]["content"].as_str().unwrap().contains("No release notes"));
    }
}
