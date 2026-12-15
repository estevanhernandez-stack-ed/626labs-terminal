//! Reports (`showReport`, report viewer spec): a title and Markdown that an
//! agent sends to be read in the Agent's own window.
//!
//! A report is text to read, never something that acts. The Markdown is
//! turned into HTML here, in Rust, and cleaned through an allowlist before
//! the window gets it:
//!
//! 1. `pulldown-cmark` parses it. Raw HTML in the Markdown is written out as
//!    escaped text. A link becomes its words, plus the address in brackets
//!    for http, https and mailto; any other target is dropped. An image
//!    becomes `[image: <alt words>]`.
//! 2. A fenced `mermaid` block becomes `<pre class="mermaid">` holding the
//!    escaped source, for the window's Mermaid to draw.
//! 3. `ammonia` keeps only the tags in [`ALLOWED_TAGS`] and no attributes
//!    but the `mermaid` class and the task-list checkbox. No `a`, no `img`.
//!
//! The reports folder keeps the last [`KEEP`]. The HTML is made again from
//! the Markdown each time a report opens, so a fix here covers old reports.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

/// The longest title, in characters (the Lab's limit too).
pub const TITLE_MAX: usize = 120;
/// The largest Markdown, in UTF-8 bytes (the Lab's limit too).
pub const MARKDOWN_MAX_BYTES: usize = 256 * 1024;
/// Reports kept on disk.
pub const KEEP: usize = 20;
/// The folder under the Agent home.
pub const FOLDER: &str = "reports";
/// The bundled Mermaid (ui/vendor/mermaid.min.js, 12.4.1). A test pins it.
pub const MERMAID_SHA256: &str = "9b5293fd4b93ee841010d1089147c585d2a29a7f9605070d2a0d8d3c32f90820";

/// The tags a report may hold after cleaning.
pub const ALLOWED_TAGS: &[&str] = &[
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "p",
    "ul",
    "ol",
    "li",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "code",
    "pre",
    "blockquote",
    "em",
    "strong",
    "del",
    "hr",
    "br",
    "span",
    "input",
];

/// Why a title or a report body is refused, or `Ok`.
pub fn check(title: &str, markdown: &str) -> Result<(), &'static str> {
    if title.trim().is_empty() {
        return Err("showReport needs args.title, one line of plain text");
    }
    if title.chars().count() > TITLE_MAX {
        return Err("showReport title is over 120 characters");
    }
    if title
        .chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
    {
        return Err("showReport title must be one line with no control characters");
    }
    if markdown.trim().is_empty() {
        return Err("showReport needs args.markdown, the report text");
    }
    if markdown.len() > MARKDOWN_MAX_BYTES {
        return Err("showReport markdown is over 256 KB");
    }
    if markdown
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r') && (c as u32) < 0x80)
    {
        return Err("showReport markdown holds control characters");
    }
    Ok(())
}

/// A link target shown after the link words, or dropped.
fn shown_address(dest: &str) -> Option<&str> {
    let lower = dest.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|s| lower.starts_with(s))
        .then_some(dest.trim())
}

/// Markdown to cleaned HTML.
pub fn render(markdown: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut events: Vec<Event> = Vec::new();
    // The address of each open link, shown when the link ends.
    let mut links: Vec<Option<String>> = Vec::new();
    let mut in_mermaid = false;
    for event in Parser::new_ext(markdown, options) {
        match event {
            // Raw HTML from the report is text, never markup.
            Event::Html(html) | Event::InlineHtml(html) => events.push(Event::Text(html)),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                // An autolink's words are its address already.
                let shown = match link_type {
                    LinkType::Autolink | LinkType::Email => None,
                    _ => shown_address(&dest_url).map(str::to_owned),
                };
                links.push(shown);
            }
            Event::End(TagEnd::Link) => {
                if let Some(Some(address)) = links.pop() {
                    events.push(Event::Html(CowStr::Borrowed(" <span class=\"address\">(")));
                    events.push(Event::Text(CowStr::from(address)));
                    events.push(Event::Html(CowStr::Borrowed(")</span>")));
                }
            }
            Event::Start(Tag::Image { .. }) => {
                events.push(Event::Text(CowStr::Borrowed("[image: ")))
            }
            Event::End(TagEnd::Image) => events.push(Event::Text(CowStr::Borrowed("]"))),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if lang.trim().eq_ignore_ascii_case("mermaid") =>
            {
                in_mermaid = true;
                events.push(Event::Html(CowStr::Borrowed("<pre class=\"mermaid\">")));
            }
            Event::End(TagEnd::CodeBlock) if in_mermaid => {
                in_mermaid = false;
                events.push(Event::Html(CowStr::Borrowed("</pre>")));
            }
            // Inside a Mermaid block the source is text (escaped on output).
            Event::Text(t) if in_mermaid => events.push(Event::Text(t)),
            other => events.push(other),
        }
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    clean(&html)
}

/// The allowlist. Run on our own output, so a parser gap still cannot pass
/// a tag or an attribute the window should never see.
fn clean(html: &str) -> String {
    let tags: HashSet<&str> = ALLOWED_TAGS.iter().copied().collect();
    let mut attributes: HashMap<&str, HashSet<&str>> = HashMap::new();
    attributes.insert(
        "input",
        ["type", "checked", "disabled"].into_iter().collect(),
    );
    let mut classes: HashMap<&str, HashSet<&str>> = HashMap::new();
    classes.insert("pre", ["mermaid"].into_iter().collect());
    classes.insert("span", ["address"].into_iter().collect());
    ammonia::Builder::new()
        .tags(tags)
        .generic_attributes(HashSet::new())
        .tag_attributes(attributes)
        .allowed_classes(classes)
        .url_schemes(HashSet::new())
        .link_rel(None)
        .clean(html)
        .to_string()
}

/// One stored report, as on disk (camelCase).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub id: String,
    pub title: String,
    /// `oauth` or `agent`.
    pub sender_kind: String,
    /// The name the Lab resolved for the sender, for display.
    pub sender_name: String,
    /// UTC epoch milliseconds.
    pub at_ms: u64,
    pub markdown: String,
}

/// One row of the Reports view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub sender_kind: String,
    pub sender_name: String,
    pub at_ms: u64,
}

/// A report ready for the window: the cleaned HTML, never the Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub id: String,
    pub title: String,
    pub sender_kind: String,
    pub sender_name: String,
    pub at_ms: u64,
    pub html: String,
}

/// A report id: 1 to 64 of A-Z, a-z, 0-9, `_` and `-`. Checked before any
/// id becomes a file name.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn folder(home: &Path) -> PathBuf {
    home.join(FOLDER)
}

fn file(home: &Path, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| folder(home).join(format!("{id}.json")))
}

fn read_all(home: &Path) -> Vec<Stored> {
    let Ok(entries) = fs::read_dir(folder(home)) else {
        return Vec::new();
    };
    let mut all: Vec<Stored> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .filter_map(|t| serde_json::from_str::<Stored>(&t).ok())
        .filter(|r| valid_id(&r.id))
        .collect();
    all.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| b.id.cmp(&a.id)));
    all
}

/// Saves a report and removes the oldest past [`KEEP`].
pub fn save(home: &Path, report: &Stored) -> io::Result<()> {
    let path = file(home, &report.id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "bad report id"))?;
    fs::create_dir_all(folder(home))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_string_pretty(report).map_err(io::Error::other)?,
    )?;
    fs::rename(&tmp, &path)?;
    for old in read_all(home).into_iter().skip(KEEP) {
        if let Some(p) = file(home, &old.id) {
            let _ = fs::remove_file(p);
        }
    }
    Ok(())
}

/// The kept reports, newest first.
pub fn list(home: &Path) -> Vec<Summary> {
    read_all(home)
        .into_iter()
        .map(|r| Summary {
            id: r.id,
            title: r.title,
            sender_kind: r.sender_kind,
            sender_name: r.sender_name,
            at_ms: r.at_ms,
        })
        .collect()
}

/// One report, rendered for the window. `None` for a bad or unknown id.
pub fn open(home: &Path, id: &str) -> Option<Opened> {
    let text = fs::read_to_string(file(home, id)?).ok()?;
    let r: Stored = serde_json::from_str(&text).ok()?;
    if r.id != id {
        return None;
    }
    Some(Opened {
        html: render(&r.markdown),
        id: r.id,
        title: r.title,
        sender_kind: r.sender_kind,
        sender_name: r.sender_name,
        at_ms: r.at_ms,
    })
}

/// Deletes one report. A bad or unknown id does nothing.
pub fn delete(home: &Path, id: &str) {
    if let Some(p) = file(home, id) {
        let _ = fs::remove_file(p);
    }
}

/// Deletes every kept report.
pub fn delete_all(home: &Path) {
    for r in read_all(home) {
        delete(home, &r.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_mermaid_is_the_pinned_one() {
        use sha2::{Digest, Sha256};
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/vendor/mermaid.min.js");
        let bytes = fs::read(&path).expect("ui/vendor/mermaid.min.js is bundled");
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, MERMAID_SHA256, "ui/vendor/mermaid.min.js changed");
    }

    #[test]
    fn report_html_loads_mermaid_from_the_app_only() {
        let page = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/report.html"))
            .unwrap();
        assert!(
            page.contains("<script src=\"vendor/mermaid.min.js\"></script>"),
            "{page}"
        );
        assert!(!page.contains("http"), "{page}");
        let conf =
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json"))
                .unwrap();
        // Script stays 'self' only; inline style is the one widening.
        assert!(
            conf.contains("\"csp\": \"default-src 'self'; style-src 'self' 'unsafe-inline'\""),
            "{conf}"
        );
        assert!(!conf.contains("unsafe-eval"), "{conf}");
    }

    #[test]
    fn raw_html_and_script_show_as_text() {
        let html = render("Hi <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n");
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(html.contains("&lt;img"), "{html}");
    }

    #[test]
    fn links_are_words_with_the_address_and_never_clickable() {
        let html = render("See [the plan](https://example.com/plan) and <https://a.example/x>.");
        assert!(!html.contains("<a"), "{html}");
        assert!(!html.contains("href"), "{html}");
        assert!(
            html.contains("the plan <span class=\"address\">(https://example.com/plan)</span>"),
            "{html}"
        );
        assert!(html.contains("https://a.example/x"), "{html}");
    }

    #[test]
    fn other_link_targets_are_dropped() {
        for md in [
            "[x](javascript:alert(1))",
            "[x](file:///C:/Windows/notepad.exe)",
            r"[x](C:\Users\x\run.bat)",
            "[x](data:text/html,hi)",
        ] {
            let html = render(md);
            assert!(!html.contains("javascript"), "{html}");
            assert!(!html.contains("file:"), "{html}");
            assert!(!html.contains("run.bat"), "{html}");
            assert!(!html.contains("data:"), "{html}");
            assert!(html.contains(">x<") || html.contains("x</p>"), "{html}");
        }
    }

    #[test]
    fn images_become_their_alt_words() {
        let html = render("![a chart](https://example.com/c.png)");
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("example.com"), "{html}");
        assert!(html.contains("[image: a chart]"), "{html}");
    }

    #[test]
    fn mermaid_blocks_keep_their_escaped_source() {
        let html = render("```mermaid\nflowchart LR\n  A[\"<b>x</b>\"] --> B\n```\n\n```rust\nfn main() {}\n```\n");
        assert!(
            html.contains("<pre class=\"mermaid\">flowchart LR"),
            "{html}"
        );
        assert!(html.contains("&lt;b&gt;x&lt;/b&gt;"), "{html}");
        assert!(html.contains("<pre><code>fn main() {}"), "{html}");
        assert!(!html.contains("language-rust"), "{html}");
    }

    #[test]
    fn tables_tasks_and_emphasis_survive_with_no_attributes() {
        let html = render(
            "| a | b |\n|:-|-:|\n| 1 | **2** |\n\n- [x] done\n- [ ] not yet\n\n~~old~~ *new*\n",
        );
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<th>a</th>"), "{html}");
        assert!(html.contains("<strong>2</strong>"), "{html}");
        assert!(!html.contains("style="), "{html}");
        assert!(html.contains("<input"), "{html}");
        assert!(html.contains("disabled"), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
        assert!(html.contains("<em>new</em>"), "{html}");
    }

    #[test]
    fn the_cleaner_drops_what_the_parser_never_writes() {
        let html = clean("<p onclick=\"x()\" style=\"color:red\">a</p><a href=\"https://x\">b</a><iframe src=\"x\"></iframe><pre class=\"mermaid evil\">c</pre><input type=\"text\" onfocus=\"x()\">");
        assert_eq!(
            html,
            "<p>a</p>b<pre class=\"mermaid\">c</pre><input type=\"text\">"
        );
    }

    #[test]
    fn checks_the_title_and_the_body() {
        assert!(check("Weekly", "# Week\r\n\tok").is_ok());
        assert!(check(&"x".repeat(TITLE_MAX), &"y".repeat(MARKDOWN_MAX_BYTES)).is_ok());
        for (title, md) in [
            ("", "x"),
            ("  ", "x"),
            ("two\nlines", "x"),
            ("bell\u{7}", "x"),
            ("x", ""),
            ("x", "nul\u{0}"),
            ("x", "esc\u{1b}[31m"),
        ] {
            assert!(check(title, md).is_err(), "{title:?} {md:?}");
        }
        assert!(check(&"x".repeat(TITLE_MAX + 1), "x").is_err());
        // 3 bytes each: over the limit in bytes, well under it in characters.
        let wide = "\u{2603}".repeat(MARKDOWN_MAX_BYTES / 3 + 1);
        assert!(check("x", &wide).is_err());
    }

    fn stored(n: u64) -> Stored {
        Stored {
            id: format!("r{n}"),
            title: format!("Report {n}"),
            sender_kind: "agent".into(),
            sender_name: "bridge".into(),
            at_ms: n,
            markdown: format!("# {n}"),
        }
    }

    #[test]
    fn keeps_the_last_twenty_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        for n in 1..=25 {
            save(dir.path(), &stored(n)).unwrap();
        }
        let all = list(dir.path());
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0].id, "r25");
        assert_eq!(all[KEEP - 1].id, "r6");
        assert!(!dir.path().join(FOLDER).join("r5.json").exists());
        let text = fs::read_to_string(dir.path().join(FOLDER).join("r25.json")).unwrap();
        assert!(text.contains("senderKind") && text.contains("atMs"));
    }

    #[test]
    fn opens_rendered_and_refuses_bad_ids() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &stored(1)).unwrap();
        let opened = open(dir.path(), "r1").unwrap();
        assert_eq!(opened.html.trim(), "<h1>1</h1>");
        for bad in ["", "../r1", r"..\r1", "r1.json", "a/b", &"x".repeat(65)] {
            assert!(open(dir.path(), bad).is_none(), "{bad}");
        }
        assert!(save(
            dir.path(),
            &Stored {
                id: "../x".into(),
                ..stored(2)
            }
        )
        .is_err());
        delete(dir.path(), "r1");
        assert!(list(dir.path()).is_empty());
    }

    #[test]
    fn delete_all_empties_the_folder_and_damaged_files_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &stored(1)).unwrap();
        save(dir.path(), &stored(2)).unwrap();
        fs::write(dir.path().join(FOLDER).join("bad.json"), "not json").unwrap();
        assert_eq!(list(dir.path()).len(), 2);
        delete_all(dir.path());
        assert!(list(dir.path()).is_empty());
    }
}
