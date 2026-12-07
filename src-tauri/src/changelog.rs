//! The launcher's change logs: the notes of the GitHub releases (the same repo the updater reads),
//! newest first, with the markdown rendered to HTML (raw HTML in the notes is escaped, not passed on).
use pulldown_cmark::{html, Event, Options, Parser};
use serde_json::{json, Value};
use std::time::Duration;

const RELEASES_URL: &str = "https://api.github.com/repos/Redllamaaa/RedLauncherOLD/releases?per_page=30";

fn render(markdown: &str) -> String {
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

/// Blocks on the network: call from an async endpoint.
pub fn fetch() -> Result<Vec<Value>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    let mut res = agent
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
