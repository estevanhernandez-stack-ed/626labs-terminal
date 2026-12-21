use super::*;

fn golden() -> Vec<(String, String)> {
    let all: serde_json::Value =
        serde_json::from_str(include_str!("../tests/report-golden.json")).unwrap();
    all.as_array()
        .unwrap()
        .iter()
        .map(|one| {
            (
                one["markdown"].as_str().unwrap().to_owned(),
                one["html"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// The output of the Agent's own code before the move here, for 36 texts.
#[test]
fn a_report_is_what_the_agent_made_before_the_move() {
    let all = golden();
    assert_eq!(all.len(), 36);
    for (markdown, html) in all {
        assert_eq!(report(&markdown), html, "{markdown:?}");
    }
}

/// The address after the words of a web link, cut away: a document shows
/// the words as a link and no address.
fn no_web_address(html: &str) -> String {
    let open = " <span class=\"address\">(";
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find(open) {
        let after = &rest[at + open.len()..];
        let end = after.find(")</span>").unwrap();
        out.push_str(&rest[..at]);
        if !after[..end].to_ascii_lowercase().starts_with("http") {
            out.push_str(&rest[at..at + open.len() + end + ")</span>".len()]);
        }
        rest = &after[end + ")</span>".len()..];
    }
    out.push_str(rest);
    out
}

/// `data-line` and the link elements, cut away.
fn bare(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find(" data-line=\"") {
        out.push_str(&rest[..at]);
        let after = &rest[at + " data-line=\"".len()..];
        rest = &after[after.find('"').unwrap() + 1..];
    }
    out.push_str(rest);
    let mut text = String::new();
    let mut rest = out.as_str();
    while let Some(at) = rest.find("<a ") {
        text.push_str(&rest[..at]);
        rest = &rest[at + rest[at..].find('>').unwrap() + 1..];
    }
    text.push_str(rest);
    text.replace("</a>", "").replace('\n', "")
}

/// A document differs from a report only by what this crate adds.
#[test]
fn a_document_is_the_report_plus_lines_and_links() {
    for (markdown, html) in golden() {
        assert_eq!(
            bare(&document(&markdown)),
            no_web_address(&html).replace('\n', ""),
            "{markdown:?}"
        );
    }
}

#[test]
fn each_block_carries_the_line_where_it_starts() {
    let text = "# Title\n\nFirst paragraph\nsecond line of it.\n\n- one\n- two\n  - deeper\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n```mermaid\ngraph TD; a-->b;\n```\n\n1. numbered\n\n## Last\n";
    let html = document(text);
    for want in [
        "<h1 data-line=\"1\">Title</h1>",
        "<p data-line=\"3\">First paragraph",
        "<li data-line=\"6\">one</li>",
        "<li data-line=\"7\">two",
        "<li data-line=\"8\">deeper</li>",
        "<blockquote data-line=\"10\">",
        "<p data-line=\"10\">quoted</p>",
        "<pre data-line=\"12\"><code>fn main() {}",
        "<li data-line=\"20\">numbered</li>",
        "<h2 data-line=\"22\">Last</h2>",
    ] {
        assert!(html.contains(want), "{want}\n{html}");
    }
    // The class and the line, in either order.
    let pre = html.split("<pre ").find(|p| p.contains("mermaid")).unwrap();
    let tag = &pre[..pre.find('>').unwrap()];
    assert!(
        tag.contains("class=\"mermaid\"") && tag.contains("data-line=\"16\""),
        "{tag}"
    );
    assert!(pre.contains("graph TD; a--&gt;b;"));
    // A report has none of it.
    assert!(!report(text).contains("data-line"));
}

#[test]
fn lines_count_the_same_with_windows_line_ends() {
    let unix = "one\n\ntwo\n\n- three\n\n# four\n";
    let windows = unix.replace('\n', "\r\n");
    for text in [unix.to_owned(), windows] {
        let html = document(&text);
        for want in [
            "<p data-line=\"1\">one</p>",
            "<p data-line=\"3\">two</p>",
            "<li data-line=\"5\">three</li>",
            "<h1 data-line=\"7\">four</h1>",
        ] {
            assert!(html.contains(want), "{want}\n{html}");
        }
    }
    let lines = Lines::of("a\nb\n\nc");
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 6].map(|offset| lines.at(offset)),
        [1, 1, 2, 2, 3, 4, 4]
    );
}

#[test]
fn a_link_names_a_file_only_by_a_plain_relative_path() {
    let yes = [
        ("plan.md", "plan.md"),
        ("docs/plan.md", "docs/plan.md"),
        ("../README.md", "../README.md"),
        ("./a/b/c.markdown", "./a/b/c.markdown"),
        ("flow.mmd", "flow.mmd"),
        ("PLAN.MD", "PLAN.MD"),
        ("plan.md#section", "plan.md"),
        ("plan.md?raw=1#x", "plan.md"),
        ("my%20plan.md", "my plan.md"),
        ("  plan.md  ", "plan.md"),
        ("caf%C3%A9.md", "caf\u{e9}.md"),
    ];
    for (dest, want) in yes {
        assert_eq!(file_target(dest).as_deref(), Some(want), "{dest}");
    }
    let no = [
        "",
        "#top",
        "plan.txt",
        "plan.md.exe",
        "plan",
        ".md",
        "docs/.md",
        "/plan.md",
        "//server/share/plan.md",
        "\\\\server\\share\\plan.md",
        "docs\\plan.md",
        "C:/plan.md",
        "c:plan.md",
        "https://example.com/plan.md",
        "file:///c:/plan.md",
        "javascript:x.md",
        "mailto:a@example.com",
        "plan.md:stream",
        "pl*n.md",
        "pl<n.md",
        "pl\"n.md",
        "pl|n.md",
        "plan%0A.md",
        "plan%00.md",
        "%5C%5Cserver%5Cshare%5Cplan.md",
        "C%3A/plan.md",
        "%2Fplan.md",
        "plan%3F.md",
        "plan%.md",
        "plan%2.md",
        "plan%zz.md",
        "plan%FF.md",
    ];
    for dest in no {
        assert_eq!(file_target(dest), None, "{dest}");
    }
    let long = format!("{}.md", "a".repeat(FILE_TARGET_MAX));
    assert_eq!(file_target(&long), None);
    let fits = format!("{}.md", "a".repeat(FILE_TARGET_MAX - 3));
    assert!(file_target(&fits).is_some());
}

#[test]
fn a_file_link_is_an_element_with_the_path_and_no_address() {
    let html = document(
        "See [the plan](docs/my%20plan.md#goal), [a \"quoted\" one](a&b's.md) and [the site](https://example.com/x.md).",
    );
    assert!(
        html.contains("<a class=\"file\" data-file=\"docs/my plan.md\">the plan</a>"),
        "{html}"
    );
    // The path is an attribute value: its own marks are escaped.
    assert!(
        html.contains("data-file=\"a&amp;b's.md\"")
            || html.contains("data-file=\"a&amp;b&#39;s.md\""),
        "{html}"
    );
    // A web address that ends like a file name is a web link.
    assert!(
        html.contains("<a class=\"web\" data-web=\"https://example.com/x.md\">the site</a>"),
        "{html}"
    );
    assert!(!html.contains("href"));
    // An autolink is never a file link, a mail address that ends like a
    // file name included.
    assert!(!document("<https://example.com/a.md>").contains("data-file"));
    assert!(!document("<notes@plan.md>").contains("<a"));
    // A path that holds the text of an entity keeps it: the window reads
    // the attribute back as the same path.
    let html = document("[x](a&amp;amp;b.md)");
    assert!(html.contains("data-file=\"a&amp;amp;b.md\""), "{html}");
    // A report has no link element at all.
    assert!(!report("[the plan](docs/plan.md)").contains("<a"));
}

#[test]
fn a_web_address_is_http_or_https_with_a_host_and_no_login() {
    let web = |d: &str| web_target(d).map(|w| (w.address, w.host));
    let ok = |d: &str, address: &str, host: &str| {
        assert_eq!(web(d), Some((address.to_owned(), host.to_owned())), "{d}");
    };
    ok("https://example.com", "https://example.com/", "example.com");
    ok(
        "  http://example.com/a?b=c&d=e#f  ",
        "http://example.com/a?b=c&d=e#f",
        "example.com",
    );
    ok(
        "HTTPS://EXAMPLE.COM/Path",
        "https://example.com/Path",
        "example.com",
    );
    ok(
        "https://example.com:443/x",
        "https://example.com/x",
        "example.com",
    );
    ok(
        "http://localhost:3000/",
        "http://localhost:3000/",
        "localhost",
    );
    ok(
        "http://127.0.0.1:8080/a",
        "http://127.0.0.1:8080/a",
        "127.0.0.1",
    );
    ok("https://[::1]/", "https://[::1]/", "[::1]");
    // A name in other letters shows in its plain form, so a look-alike
    // letter cannot pass for another site.
    ok(
        "https://ex\u{e4}mple.com/",
        "https://xn--exmple-cua.com/",
        "xn--exmple-cua.com",
    );
    ok(
        "https://example.com/a b".replace(' ', "%20").as_str(),
        "https://example.com/a%20b",
        "example.com",
    );
    ok(
        "https://example.com/caf\u{e9}",
        "https://example.com/caf%C3%A9",
        "example.com",
    );
    for no in [
        "",
        "   ",
        "example.com",
        "www.example.com/a",
        "//example.com/a",
        "http:example.com",
        "http:/example.com",
        "https://",
        "https:///",
        "ftp://example.com/a",
        "file:///c:/x",
        "javascript:alert(1)",
        "data:text/html,x",
        "mailto:a@example.com",
        "ms-settings:display",
        "vscode://file/c:/x",
        "search-ms:query=x",
        // A login in front of the host: reads as one site, goes to another.
        "https://example.com@evil.example/",
        "https://user:pass@example.com/",
        "https://user@example.com/",
        "https://:pass@example.com/",
        "https://example.com/a b",
        "https://example.com/a\tb",
        "https://example.com/a\nb",
        "https://exam\u{0}ple.com/",
        "https://example.com\\@evil.example/",
        "https:\\\\example.com",
        "https://exa mple.com/",
        "https://%00/",
        "docs/plan.md",
        "C:\\docs\\plan.md",
    ] {
        assert_eq!(web(no), None, "{no:?}");
    }
    // The length is counted on what goes in and on what comes out.
    let fits = format!("https://example.com/{}", "a".repeat(WEB_TARGET_MAX - 20));
    assert_eq!(fits.len(), WEB_TARGET_MAX);
    assert!(web(&fits).is_some());
    assert_eq!(web(&format!("{fits}a")), None);
    // Too long as written, also when the parser would write it shorter.
    let shrinks = format!("https://example.com/{}", "./".repeat(1100));
    assert!(shrinks.len() > WEB_TARGET_MAX);
    assert_eq!(web(&shrinks), None);
    assert_eq!(
        web(&shrinks[..WEB_TARGET_MAX]).map(|w| w.0),
        Some("https://example.com/".to_owned())
    );
    let grows = format!("https://example.com/{}", "\u{e9}".repeat(600));
    assert!(grows.len() <= WEB_TARGET_MAX);
    assert_eq!(web(&grows), None, "600 letters become 3,600 bytes");
}

#[test]
fn the_answer_given_back_is_the_same_answer() {
    for d in [
        "https://example.com",
        "HTTPS://EXAMPLE.COM:443/A?b=C#D",
        "http://localhost:3000",
        "https://ex\u{e4}mple.com/caf\u{e9}?q=\u{e9}#\u{e9}",
        "https://example.com/a%20b/%7Ec?x=%26&y=a+b",
        "https://example.com/a/../b/./c",
        "https://///example.com//a",
        "https://@example.com/",
        "https://example.com/'\"<>|^`{}",
        "http://[::ffff:1.2.3.4]:81/",
        "http://0x7f.1/",
    ] {
        let first = web_target(d).unwrap_or_else(|| panic!("{d}"));
        assert_eq!(web_target(&first.address), Some(first.clone()), "{d}");
        // What the window gets back out of the attribute is the address.
        // (Markdown itself does not take an angle bracket in a target.)
        if d.contains(['<', '>']) {
            continue;
        }
        let html = document(&format!("[x](<{d}>)"));
        assert!(
            html.contains(&format!("data-web=\"{}\"", escaped(&first.address)))
                || html.contains(&format!(
                    "data-web=\"{}\"",
                    escaped(&first.address).replace("&#39;", "'")
                )),
            "{d}\n{html}"
        );
    }
}

#[test]
fn a_web_link_is_an_element_with_the_address_and_no_href() {
    let html = document(
        "See [the site](https://example.com/a?b=c&d=e \"a title\"), <https://a.example/x>, [mail](mailto:a@example.com), <me@example.com>, [js](javascript:alert(1)), [login](https://example.com@evil.example/) and [ftp](ftp://example.com/a).",
    );
    assert!(
        html.contains(
            "<a class=\"web\" data-web=\"https://example.com/a?b=c&amp;d=e\">the site</a>"
        ),
        "{html}"
    );
    // An autolink is a web link too: its words are its address.
    assert!(
        html.contains("<a class=\"web\" data-web=\"https://a.example/x\">https://a.example/x</a>"),
        "{html}"
    );
    assert_eq!(html.matches("<a ").count(), 2, "{html}");
    // Mail stays words plus the address; a mail autolink stays words.
    assert!(html.contains("mail <span class=\"address\">(mailto:a@example.com)</span>"));
    assert!(html.contains(", me@example.com,"));
    // An address with a login is not a link: its words, then the address
    // as text, as a report shows it.
    assert!(
        html.contains("login <span class=\"address\">(https://example.com@evil.example/)</span>"),
        "{html}"
    );
    assert!(html.contains(" js, ") && html.contains(" ftp."), "{html}");
    assert!(!html.contains("href") && !html.contains("title") && !html.contains("javascript"));
    // Words with their own marks stay inside the element.
    let html = document("[nested *em* `code`](https://example.com/n)");
    assert!(
        html.contains(
            "<a class=\"web\" data-web=\"https://example.com/n\">nested <em>em</em> <code>code</code></a>"
        ),
        "{html}"
    );
    // A reference link, and a picture inside a link.
    let html = document(
        "[ref][r]\n\n[![pic](a.png)](https://example.com)\n\n[r]: https://example.com/ref\n",
    );
    assert!(html.contains("<a class=\"web\" data-web=\"https://example.com/ref\">ref</a>"));
    assert!(html.contains("<a class=\"web\" data-web=\"https://example.com/\">[image: pic]</a>"));
    // A report has no link element: words, then the address as written.
    let report = report("[the site](https://example.com) <https://a.example/x>");
    assert_eq!(
        report,
        "<p>the site <span class=\"address\">(https://example.com)</span> https://a.example/x</p>\n"
    );
}

#[test]
fn the_text_cannot_write_its_own_lines_links_or_markup() {
    let html = document(
        "<a class=\"file\" data-file=\"C:/Windows/x.md\">raw</a>\n\n<p data-line=\"999\">raw</p>\n\n<script>alert(1)</script>\n\n[x](plan.md\" onclick=\"alert(1))\n",
    );
    // Its own markup arrives as text: every `<` of it is escaped. So the
    // only elements are the ones this crate wrote.
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "{html}"
    );
    assert!(html.contains("&lt;a class=\"file\" data-file=\"C:/Windows/x.md\"&gt;"));
    assert!(html.contains("&lt;p data-line=\"999\"&gt;"));
    let tags: Vec<&str> = html
        .split('<')
        .skip(1)
        .map(|t| t.split('>').next().unwrap())
        .filter(|t| !t.starts_with('/'))
        .collect();
    for tag in &tags {
        let name = tag.split(' ').next().unwrap();
        assert!(name == "p", "{tag}");
        let line: usize = tag
            .strip_prefix("p data-line=\"")
            .and_then(|t| t.strip_suffix('"'))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{tag}"));
        assert!((1..=7).contains(&line), "{tag}");
    }
    assert!(!tags.is_empty());
}

#[test]
fn a_diagram_file_is_one_escaped_mermaid_block() {
    let html =
        diagram("flowchart LR\n  A[\"<b>x</b>\"] --> B & C\n</pre><script>alert(1)</script>");
    assert!(html.starts_with("<pre class=\"mermaid\">"), "{html}");
    assert!(html.ends_with("</pre>"));
    assert_eq!(html.matches("<pre").count(), 1);
    assert!(!html.contains("<script") && !html.contains("<b>"));
    assert!(html.contains("&lt;b&gt;x&lt;/b&gt;"));
    assert_eq!(diagram(""), "<pre class=\"mermaid\"></pre>");
}

#[test]
fn the_cleaner_drops_what_the_parser_never_writes() {
    let dirty = "<p onclick=\"x()\" style=\"color:red\" data-line=\"3\">a</p><a href=\"https://x\" class=\"file evil\" data-file=\"b.md\" onclick=\"x()\">b</a><a href=\"other.md\">r</a><iframe src=\"x\"></iframe><pre class=\"mermaid evil\">c</pre><input type=\"text\" onfocus=\"x()\"><img src=\"x\">";
    let html = clean(dirty, Kind::Report);
    assert!(html.contains("<p>a</p>"), "{html}");
    assert!(!html.contains("<a") && html.contains('b'));
    assert!(!html.contains("iframe") && !html.contains("<img"));
    assert!(html.contains("<pre class=\"mermaid\">c</pre>"));
    assert!(!html.contains("onfocus") && !html.contains("onclick") && !html.contains("style"));

    let html = clean(dirty, Kind::Document);
    assert!(html.contains("<p data-line=\"3\">a</p>"), "{html}");
    assert!(
        html.contains("<a class=\"file\" data-file=\"b.md\">b</a>")
            || html.contains("<a data-file=\"b.md\" class=\"file\">b</a>"),
        "{html}"
    );
    let web = clean(
        "<a href=\"https://x\" class=\"web evil\" data-web=\"https://y/\" title=\"t\" target=\"_blank\">w</a>",
        Kind::Document,
    );
    assert!(
        web == "<a class=\"web\" data-web=\"https://y/\">w</a>"
            || web == "<a data-web=\"https://y/\" class=\"web\">w</a>",
        "{web}"
    );
    assert!(!html.contains("href") && !html.contains("evil"));
    assert!(!html.contains("iframe") && !html.contains("<img"));
    assert!(!html.contains("onfocus") && !html.contains("onclick") && !html.contains("style"));
    // A line on a tag that never carries one is dropped.
    assert!(!clean(
        "<td data-line=\"1\">x</td><span data-line=\"2\">y</span>",
        Kind::Document
    )
    .contains("data-line"));
}

#[test]
fn every_line_tag_is_an_allowed_tag() {
    for tag in LINE_TAGS {
        assert!(ALLOWED_TAGS.contains(tag), "{tag}");
    }
    assert!(!ALLOWED_TAGS.contains(&"a") && !ALLOWED_TAGS.contains(&"img"));
}
