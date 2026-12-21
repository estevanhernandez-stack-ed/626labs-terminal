//! Markdown to cleaned HTML, for text that is read and never acts.
//!
//! The text is untrusted: an agent's report, a README from the net, a plan
//! that a session wrote. It is turned into HTML here, in Rust, and cleaned
//! through an allowlist before a window gets it:
//!
//! 1. `pulldown-cmark` parses it. Raw HTML in the Markdown is written out as
//!    escaped text. A link becomes its words, plus the address in brackets
//!    for http, https and mailto; any other target is dropped. An image
//!    becomes `[image: <alt words>]`.
//! 2. A fenced `mermaid` block becomes `<pre class="mermaid">` holding the
//!    escaped source, for the window's Mermaid to draw.
//! 3. `ammonia` keeps only the tags in [`ALLOWED_TAGS`] and no attributes
//!    but the `mermaid` class and the task-list checkbox. No `img`.
//!
//! [`report`] is that, and no more: the Agent's `showReport`.
//!
//! [`document`] is for a file in the Terminal's panel. It adds three things,
//! all written by this code and never taken from the file's own HTML:
//!
//! - `data-line` on a paragraph, heading, list item, code block and block
//!   quote: the 1-based line of the source where the block starts, so the
//!   window can say which lines a selection came from. Tables carry none.
//! - A link to another Markdown file by a relative path becomes
//!   `<a class="file" data-file="<path>">`. There is no `href`, so the web
//!   view has nowhere to go by itself; the window asks Rust to open the
//!   path, and Rust decides (see [`file_target`]).
//! - A link to an `http` or `https` address becomes
//!   `<a class="web" data-web="<address>">`, again with no `href`. The
//!   address is the one [`web_target`] wrote out, so what the window shows
//!   in its confirm is, letter for letter, what Rust is asked to open.
//!
//! [`diagram`] wraps the text of a `.mmd` file as one Mermaid block.

use std::collections::{HashMap, HashSet};

use pulldown_cmark::{CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

/// The tags a report may hold after cleaning. A document may also hold `a`.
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

/// The tags that carry `data-line` in a document.
pub const LINE_TAGS: &[&str] = &[
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "p",
    "li",
    "pre",
    "blockquote",
];

/// The file types a document link may name.
pub const FILE_TYPES: &[&str] = &[".md", ".markdown", ".mmd"];

/// The SHA-256 of the bundled Mermaid (`mermaid.min.js`, 12.4.1) that
/// draws a `pre.mermaid` block. Each app carries its own copy of the file
/// in `ui/vendor`, and a test in each app holds that copy to this value.
pub const MERMAID_SHA256: &str = "9b5293fd4b93ee841010d1089147c585d2a29a7f9605070d2a0d8d3c32f90820";

/// The longest path a document link may hold, in bytes.
pub const FILE_TARGET_MAX: usize = 1024;

/// The longest web address a document link may hold, in bytes.
pub const WEB_TARGET_MAX: usize = 2048;

/// A web address that a document link may name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Web {
    /// The whole address, written out again by the parser.
    pub address: String,
    /// The host of it: a name (an international name in its `xn--` form)
    /// or a number.
    pub host: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Report,
    Document,
}

/// A report: Markdown to cleaned HTML, with no links and no line numbers.
pub fn report(markdown: &str) -> String {
    render(markdown, Kind::Report)
}

/// A file for the panel: as [`report`], plus `data-line` on blocks and
/// links to other Markdown files.
pub fn document(markdown: &str) -> String {
    render(markdown, Kind::Document)
}

/// The text of a `.mmd` file as one Mermaid block.
pub fn diagram(source: &str) -> String {
    let html = format!("<pre class=\"mermaid\">{}</pre>", escaped(source));
    clean(&html, Kind::Document)
}

/// A link target shown after the link words, or dropped.
fn shown_address(dest: &str) -> Option<&str> {
    let lower = dest.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|s| lower.starts_with(s))
        .then_some(dest.trim())
}

/// The web address that a link names, or `None`.
///
/// Text rules only. The address must start with `http://` or `https://`,
/// hold no space, control character or backslash, parse as an address with
/// a host, and carry no user name or password (`https://bank.com@evil.com`
/// reads as one site and goes to another). The answer is the address as
/// the parser writes it out again: the host in lower case, an
/// international name as `xn--`, other marks as `%xx`. To give the answer
/// back to this function gives the same answer.
pub fn web_target(dest: &str) -> Option<Web> {
    let text = dest.trim();
    if text.is_empty() || text.len() > WEB_TARGET_MAX {
        return None;
    }
    if text
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return None;
    }
    let url = ammonia::Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str().filter(|h| !h.is_empty())?.to_owned();
    let address = url.as_str().to_owned();
    (address.len() <= WEB_TARGET_MAX).then_some(Web { address, host })
}

/// The relative path of another Markdown file that a link names, or `None`.
///
/// Text rules only; nothing here touches the disk. The fragment and the
/// query are cut, then `%xx` is decoded. The path must end in one of
/// [`FILE_TYPES`] and hold no colon (so no scheme and no drive), no
/// backslash (so no network path), no leading slash and no control or
/// wildcard character. `..` may stay: where the path ends up is for the
/// caller to resolve and to refuse.
pub fn file_target(dest: &str) -> Option<String> {
    let cut = dest.trim().split(['#', '?']).next().unwrap_or("");
    let path = percent_decoded(cut)?;
    if path.is_empty() || path.len() > FILE_TARGET_MAX || path.starts_with('/') {
        return None;
    }
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, ':' | '\\' | '<' | '>' | '"' | '|' | '*' | '?'))
    {
        return None;
    }
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or("");
    FILE_TYPES
        .iter()
        .any(|t| name.ends_with(t) && name.len() > t.len())
        .then_some(path)
}

/// `%xx` decoded, or `None` for a broken escape or bytes that are not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Text for the inside of an element or of a quoted attribute.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The 1-based line of a byte offset.
struct Lines(Vec<usize>);

impl Lines {
    fn of(text: &str) -> Self {
        Self(
            text.bytes()
                .enumerate()
                .filter_map(|(i, b)| (b == b'\n').then_some(i))
                .collect(),
        )
    }
    fn at(&self, offset: usize) -> usize {
        1 + self.0.partition_point(|&newline| newline < offset)
    }
}

/// What an open link turned into.
enum Open {
    /// Words, and the address to show after them.
    Words(Option<String>),
    /// An `a` element that names a file or a web address.
    Element,
}

fn is_mermaid(kind: &CodeBlockKind) -> bool {
    matches!(kind, CodeBlockKind::Fenced(lang) if lang.trim().eq_ignore_ascii_case("mermaid"))
}

fn html(text: String) -> Event<'static> {
    Event::Html(CowStr::from(text))
}

fn render(markdown: &str, kind: Kind) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let lines = Lines::of(markdown);
    let document = kind == Kind::Document;
    let mut events: Vec<Event> = Vec::new();
    let mut links: Vec<Open> = Vec::new();
    let mut in_mermaid = false;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        let line = lines.at(range.start);
        match event {
            // Raw HTML from the text is text, never markup.
            Event::Html(raw) | Event::InlineHtml(raw) => events.push(Event::Text(raw)),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let plain = !matches!(link_type, LinkType::Autolink | LinkType::Email);
                let file = (document && plain)
                    .then(|| file_target(&dest_url))
                    .flatten();
                if let Some(path) = file {
                    events.push(html(format!(
                        "<a class=\"file\" data-file=\"{}\">",
                        escaped(&path)
                    )));
                    links.push(Open::Element);
                } else if let Some(web) = (document && link_type != LinkType::Email)
                    .then(|| web_target(&dest_url))
                    .flatten()
                {
                    events.push(html(format!(
                        "<a class=\"web\" data-web=\"{}\">",
                        escaped(&web.address)
                    )));
                    links.push(Open::Element);
                } else {
                    // An autolink's words are its address already.
                    let shown = plain
                        .then(|| shown_address(&dest_url).map(str::to_owned))
                        .flatten();
                    links.push(Open::Words(shown));
                }
            }
            Event::End(TagEnd::Link) => match links.pop() {
                Some(Open::Element) => events.push(Event::Html(CowStr::Borrowed("</a>"))),
                Some(Open::Words(Some(address))) => {
                    events.push(Event::Html(CowStr::Borrowed(" <span class=\"address\">(")));
                    events.push(Event::Text(CowStr::from(address)));
                    events.push(Event::Html(CowStr::Borrowed(")</span>")));
                }
                _ => {}
            },
            Event::Start(Tag::Image { .. }) => {
                events.push(Event::Text(CowStr::Borrowed("[image: ")))
            }
            Event::End(TagEnd::Image) => events.push(Event::Text(CowStr::Borrowed("]"))),
            Event::Start(Tag::CodeBlock(block)) if is_mermaid(&block) => {
                in_mermaid = true;
                events.push(if document {
                    html(format!("<pre class=\"mermaid\" data-line=\"{line}\">"))
                } else {
                    Event::Html(CowStr::Borrowed("<pre class=\"mermaid\">"))
                });
            }
            Event::End(TagEnd::CodeBlock) if in_mermaid => {
                in_mermaid = false;
                events.push(Event::Html(CowStr::Borrowed("</pre>")));
            }
            // Inside a Mermaid block the source is text (escaped on output).
            Event::Text(t) if in_mermaid => events.push(Event::Text(t)),
            // A block's start, with its line. The writer closes each of
            // these tags from the end event and keeps no state for them.
            Event::Start(Tag::Paragraph) if document => {
                events.push(html(format!("<p data-line=\"{line}\">")))
            }
            Event::Start(Tag::Heading { level, .. }) if document => {
                events.push(html(format!("<{level} data-line=\"{line}\">")))
            }
            Event::Start(Tag::Item) if document => {
                events.push(html(format!("<li data-line=\"{line}\">")))
            }
            Event::Start(Tag::BlockQuote(_)) if document => {
                events.push(html(format!("<blockquote data-line=\"{line}\">")))
            }
            Event::Start(Tag::CodeBlock(_)) if document => {
                events.push(html(format!("<pre data-line=\"{line}\"><code>")))
            }
            other => events.push(other),
        }
    }
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events.into_iter());
    clean(&out, kind)
}

/// The allowlist. Run on our own output, so a parser gap still cannot pass
/// a tag or an attribute the window should never see.
fn clean(html: &str, kind: Kind) -> String {
    let mut tags: HashSet<&str> = ALLOWED_TAGS.iter().copied().collect();
    let mut attributes: HashMap<&str, HashSet<&str>> = HashMap::new();
    attributes.insert(
        "input",
        ["type", "checked", "disabled"].into_iter().collect(),
    );
    let mut classes: HashMap<&str, HashSet<&str>> = HashMap::new();
    classes.insert("pre", ["mermaid"].into_iter().collect());
    classes.insert("span", ["address"].into_iter().collect());
    if kind == Kind::Document {
        tags.insert("a");
        attributes.insert("a", ["data-file", "data-web"].into_iter().collect());
        classes.insert("a", ["file", "web"].into_iter().collect());
        for tag in LINE_TAGS {
            attributes.insert(tag, ["data-line"].into_iter().collect());
        }
    }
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

#[cfg(test)]
mod tests;
