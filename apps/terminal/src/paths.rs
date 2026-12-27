//! Paths to Markdown files in a tab's output.
//!
//! The window marks them, and a Ctrl+click on one opens it in the panel
//! (`ui/paths.js`). This module only reads text: it never touches the
//! disk, and a path it finds is only a place to click. The open itself goes
//! through `doc::open`, which runs every check.
//!
//! One form reads Windows paths and one reads Unix paths. On Unix the only
//! slash is `/`, and there is no drive. `~/` stays in the text as it is:
//! `doc` puts the home folder in. `~someone/` is not marked, and neither is
//! any part of a web address.

use serde::Serialize;

/// The longest line that is read, in characters. A wrapped line is one line.
pub const MAX_LINE: usize = 4096;
/// The most paths that one line gives.
pub const MAX_FOUND: usize = 20;
/// The longest path, in characters.
pub const MAX_PATH: usize = 1024;

/// The file types the panel opens, as a path ends. The same three as
/// `mdrender::FILE_TYPES`; a test holds the two together.
const TYPES: [&str; 3] = [".markdown", ".mmd", ".md"];

/// One path in a line. The offsets count UTF-16 units, as the window
/// counts its text, and `end` is the unit after the last one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

/// What ends a path that is not in quotes.
fn is_break(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '<' | '>' | '|' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
        )
}

#[cfg(windows)]
fn is_slash(c: char) -> bool {
    c == '/' || c == '\\'
}

#[cfg(unix)]
fn is_slash(c: char) -> bool {
    c == '/'
}

fn ends_with_type(text: &[char]) -> bool {
    TYPES.iter().any(|t| {
        let t: Vec<char> = t.chars().collect();
        text.len() > t.len()
            && text[text.len() - t.len()..]
                .iter()
                .zip(&t)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
            // A name that is only the type (`.md`, `docs/.md`) is no file.
            && !is_slash(text[text.len() - t.len() - 1])
    })
}

/// What may follow the type: a line and a column (`:12`, `:12:3`), then,
/// outside quotes, the marks that end a sentence.
fn tail_ok(tail: &[char], quoted: bool) -> bool {
    let mut i = 0;
    for _ in 0..2 {
        if i < tail.len() && tail[i] == ':' {
            let digits = tail[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if digits == 0 {
                break;
            }
            i += 1 + digits;
        }
    }
    if quoted {
        return i == tail.len();
    }
    tail[i..].iter().all(|c| matches!(c, '.' | ':' | '!'))
}

/// A drive at `at`: a letter, a colon, a slash.
#[cfg(windows)]
fn drive_at(text: &[char], at: usize) -> bool {
    at + 2 < text.len()
        && text[at].is_ascii_alphabetic()
        && text[at + 1] == ':'
        && is_slash(text[at + 2])
}

/// A web address, or a path on another machine.
fn is_remote(piece: &[char]) -> bool {
    piece.windows(3).any(|w| w == [':', '/', '/'])
        || (piece.len() >= 2 && is_slash(piece[0]) && is_slash(piece[1]))
}

/// The path in one piece of a line, as the first and the end character of
/// it. `quoted` is a piece that stood between quotes: it is a path as a
/// whole or not at all, and it may hold spaces.
#[cfg(windows)]
fn path_in(piece: &[char], quoted: bool) -> Option<(usize, usize)> {
    // A web address is not a file.
    if piece.windows(3).any(|w| w == [':', '/', '/']) {
        return None;
    }
    if quoted
        && piece
            .iter()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '|' | '*' | '?'))
    {
        return None;
    }
    let end = (1..=piece.len())
        .rev()
        .find(|&e| ends_with_type(&piece[..e]) && tail_ok(&piece[e..], quoted))?;
    let path = &piece[..end];

    // A colon belongs to a drive, at the start. Outside quotes, what stands
    // before another colon or an equals sign is not the path
    // (`error:docs/a.md`, `--file=docs/a.md`), and neither is one `@`.
    let mut start = 0;
    if quoted {
        if path.iter().skip(2).any(|c| *c == ':')
            || (path.len() > 1 && path[1] == ':' && !drive_at(path, 0))
            || path[0] == ':'
        {
            return None;
        }
        if path[0].is_whitespace() || path[end - 1].is_whitespace() {
            return None;
        }
    } else {
        for i in (0..end).rev() {
            if path[i] == '=' {
                start = i + 1;
                break;
            }
            if path[i] == ':' {
                start = if i >= 1
                    && drive_at(path, i - 1)
                    && (i == 1 || matches!(path[i - 2], ':' | '=' | '@'))
                {
                    i - 1
                } else {
                    i + 1
                };
                break;
            }
        }
        if start < end && path[start] == '@' {
            start += 1;
        }
    }
    let path = &path[start..];
    if path.is_empty() || path.len() > MAX_PATH || !ends_with_type(path) {
        return None;
    }
    // A network path never opens: it is not marked.
    if path.len() >= 2 && is_slash(path[0]) && is_slash(path[1]) {
        return None;
    }
    Some((start, end))
}

/// The Unix form of the rule above: the same, with no drive, and with no
/// `~someone/`.
#[cfg(unix)]
fn path_in(piece: &[char], quoted: bool) -> Option<(usize, usize)> {
    // A web address is not a file.
    if piece.windows(3).any(|w| w == [':', '/', '/']) {
        return None;
    }
    if quoted
        && piece
            .iter()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '|' | '*' | '?'))
    {
        return None;
    }
    let end = (1..=piece.len())
        .rev()
        .find(|&e| ends_with_type(&piece[..e]) && tail_ok(&piece[e..], quoted))?;
    let path = &piece[..end];

    // Outside quotes, what stands before a colon or an equals sign is not the
    // path (`error:docs/a.md`, `--file=docs/a.md`), and neither is one `@`.
    // In quotes a colon means a sentence, which is read word by word.
    let mut start = 0;
    if quoted {
        if path.contains(&':') || path[0].is_whitespace() || path[end - 1].is_whitespace() {
            return None;
        }
    } else {
        start = path
            .iter()
            .rposition(|c| matches!(c, ':' | '='))
            .map_or(0, |i| i + 1);
        if start < end && path[start] == '@' {
            start += 1;
        }
    }
    let path = &path[start..];
    if path.is_empty() || path.len() > MAX_PATH || !ends_with_type(path) {
        return None;
    }
    // A network form never opens: it is not marked.
    if path.starts_with(&['/', '/']) {
        return None;
    }
    // `~/` is the home folder. `~someone/` is not put in, so not marked.
    if path[0] == '~' && path.contains(&'/') && path.get(1) != Some(&'/') {
        return None;
    }
    Some((start, end))
}

/// True when `at` stands in a web address: from its scheme to the next space,
/// double quote, backtick, angle bracket or bar. The words of a line break at
/// marks that an address may hold (`?`, `(`, `,`), and no piece of one is a
/// file.
#[cfg(unix)]
fn in_web_address(line: &[char], at: usize) -> bool {
    let stops =
        |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '`' | '<' | '>' | '|');
    let scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-');
    line.windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [':', '/', '/'])
        .any(|(mark, _)| {
            if at < mark {
                line[at..mark].iter().all(|c| scheme(*c))
            } else {
                !line[mark..=at].iter().any(|c| stops(*c))
            }
        })
}

/// The paths to Markdown files in one line of text, in order.
pub fn find(line: &str) -> Vec<Found> {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() > MAX_LINE {
        return Vec::new();
    }
    let mut units = Vec::with_capacity(chars.len() + 1);
    let mut unit = 0;
    for c in &chars {
        units.push(unit);
        unit += c.len_utf16();
    }
    units.push(unit);

    let mut out = Vec::new();
    let add = |from: usize, to: usize, out: &mut Vec<Found>| {
        #[cfg(unix)]
        if in_web_address(&chars, from) {
            return;
        }
        out.push(Found {
            start: units[from],
            end: units[to],
            text: chars[from..to].iter().collect(),
        });
    };
    let mut i = 0;
    while i < chars.len() && out.len() < MAX_FOUND {
        let c = chars[i];
        if is_quote(c) {
            if let Some(close) = (i + 1..chars.len()).find(|&j| chars[j] == c) {
                let piece = &chars[i + 1..close];
                if let Some((s, e)) = path_in(piece, true) {
                    add(i + 1 + s, i + 1 + e, &mut out);
                    i = close + 1;
                    continue;
                }
                // A web address or a network path in quotes: no part of it
                // is a file to open.
                if is_remote(piece) {
                    i = close + 1;
                    continue;
                }
            }
            // Not a path in quotes (an apostrophe, a sentence in quotes):
            // the words after it are read one by one.
            i += 1;
            continue;
        }
        if is_break(c) {
            i += 1;
            continue;
        }
        let end = (i..chars.len())
            .find(|&j| is_break(chars[j]) || is_quote(chars[j]))
            .unwrap_or(chars.len());
        if let Some((s, e)) = path_in(&chars[i..end], false) {
            add(i + s, i + e, &mut out);
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<String> {
        find(line).into_iter().map(|f| f.text).collect()
    }

    #[cfg(unix)]
    #[test]
    fn unix_paths_of_the_three_types_are_found() {
        assert_eq!(texts("wrote docs/plan.md"), ["docs/plan.md"]);
        assert_eq!(
            texts("/Users/someone/notes/Plan.MD"),
            ["/Users/someone/notes/Plan.MD"]
        );
        assert_eq!(texts("./x.md ../up/a.md"), ["./x.md", "../up/a.md"]);
        assert_eq!(texts("~/x.md and /abs/x.md"), ["~/x.md", "/abs/x.md"]);
        assert_eq!(
            texts("see README.markdown and flow.mmd now"),
            ["README.markdown", "flow.mmd"]
        );
        // `~someone/` is not put in, so it is not marked.
        assert_eq!(texts("~someone/x.md"), Vec::<String>::new());
        assert_eq!(texts("'~someone/a b.md'"), ["b.md"]);
        // A name alone may start with `~`.
        assert_eq!(texts("~draft.md"), ["~draft.md"]);
        assert_eq!(texts("docs/.md and .md"), Vec::<String>::new());
    }

    #[cfg(unix)]
    #[test]
    fn what_stands_around_a_unix_path_is_not_part_of_it() {
        for line in [
            "(docs/plan.md)",
            "[plan](docs/plan.md)",
            "Read docs/plan.md.",
            "docs/plan.md: done",
            "docs/plan.md:12:3: warning",
            "error:docs/plan.md",
            "--file=docs/plan.md",
            "@docs/plan.md",
            "`docs/plan.md`",
            "<docs/plan.md>",
        ] {
            assert_eq!(texts(line), ["docs/plan.md"], "{line}");
        }
        assert_eq!(texts("--file=~/a.md"), ["~/a.md"]);
        assert_eq!(texts("a.md, b.md; c.md!"), ["a.md", "b.md", "c.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_path_in_quotes_may_hold_spaces() {
        assert_eq!(
            texts(r#"open "/Users/someone/my docs/the plan.md" now"#),
            ["/Users/someone/my docs/the plan.md"]
        );
        assert_eq!(texts("'~/notes (old)/a b.md'"), ["~/notes (old)/a b.md"]);
        assert_eq!(texts(r#""docs/plan.md:12""#), ["docs/plan.md"]);
        assert_eq!(texts(r#""see docs/plan.md for more""#), ["docs/plan.md"]);
        assert_eq!(texts(r#""error: docs/plan.md""#), ["docs/plan.md"]);
        assert_eq!(texts("don't open docs/a.md 'til later"), ["docs/a.md"]);
        assert_eq!(texts(r#"" a.md""#), ["a.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn no_part_of_a_web_address_is_a_unix_path() {
        for line in [
            "https://host/x.md",
            "see http://example.com/a.md.",
            "file:///Users/someone/a.md",
            "(https://host/x.md)",
            "[x](https://host/x.md)",
            "<https://host/x.md>",
            "'https://host/x.md'",
            "`https://host/x.md`",
            r#""https://example.com/a b.md""#,
            "url=https://host/x.md",
            // Marks that break a line into words may stand in an address.
            "https://host/wiki/A_(b)/x.md",
            "https://host/p?file=docs/a.md",
            "https://host/a,b/c.md",
            "https://host/a;v=1/c.md",
            "https://host/#[1]/c.md",
            "//server/share/a.md",
        ] {
            assert_eq!(texts(line), Vec::<String>::new(), "{line}");
        }
        // What stands beside an address is still found.
        assert_eq!(
            texts("a.md https://host/x.md docs/b.md"),
            ["a.md", "docs/b.md"]
        );
        assert_eq!(texts("[a.md](https://host/x)"), ["a.md"]);
    }

    #[cfg(windows)]
    #[test]
    fn paths_of_the_three_types_are_found() {
        assert_eq!(texts("wrote docs/plan.md"), ["docs/plan.md"]);
        assert_eq!(texts(r"C:\work\notes\Plan.MD"), [r"C:\work\notes\Plan.MD"]);
        assert_eq!(
            texts("see README.markdown and flow.mmd now"),
            ["README.markdown", "flow.mmd"]
        );
        assert_eq!(
            texts(r"..\up\a.md ./here/b.md"),
            [r"..\up\a.md", "./here/b.md"]
        );
        // The longest type wins: this is one `.mmd`, not a `.md` with a tail.
        assert_eq!(texts("x.mmd"), ["x.mmd"]);
    }

    #[test]
    fn other_files_and_bare_types_are_not() {
        for line in [
            "",
            "src/main.rs and Cargo.toml",
            "plan.md.bak",
            "plan.mdx",
            "plan.md5",
            "plan.md-old",
            ".md",
            "docs/.md",
            "the .md files",
            "markdown",
            "a.txt:12",
        ] {
            assert_eq!(texts(line), Vec::<String>::new(), "{line}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn what_stands_around_a_path_is_not_part_of_it() {
        assert_eq!(texts("(docs/plan.md)"), ["docs/plan.md"]);
        assert_eq!(texts("[plan](docs/plan.md)"), ["docs/plan.md"]);
        assert_eq!(texts("Read docs/plan.md."), ["docs/plan.md"]);
        assert_eq!(texts("docs/plan.md: done"), ["docs/plan.md"]);
        assert_eq!(texts("docs/plan.md:12:3: warning"), ["docs/plan.md"]);
        assert_eq!(texts("docs/plan.md:12"), ["docs/plan.md"]);
        assert_eq!(texts("a.md, b.md; c.md!"), ["a.md", "b.md", "c.md"]);
        assert_eq!(texts("error:docs/a.md"), ["docs/a.md"]);
        assert_eq!(texts("--file=docs/a.md"), ["docs/a.md"]);
        assert_eq!(texts(r"--file=C:\w\a.md"), [r"C:\w\a.md"]);
        assert_eq!(texts(r"note:C:\w\a.md"), [r"C:\w\a.md"]);
        assert_eq!(texts("@docs/plan.md"), ["docs/plan.md"]);
        assert_eq!(texts("`docs/plan.md`"), ["docs/plan.md"]);
        assert_eq!(texts("<docs/plan.md>"), ["docs/plan.md"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_in_quotes_may_hold_spaces() {
        assert_eq!(
            texts(r#"open "C:\my docs\the plan.md" now"#),
            [r"C:\my docs\the plan.md"]
        );
        assert_eq!(texts("'notes (old)/a b.md'"), ["notes (old)/a b.md"]);
        assert_eq!(texts(r#""docs/plan.md:12""#), ["docs/plan.md"]);
        // A sentence in quotes is read word by word.
        assert_eq!(texts(r#""see docs/plan.md for more""#), ["docs/plan.md"]);
        // An apostrophe is not a quote.
        assert_eq!(texts("don't open docs/a.md 'til later"), ["docs/a.md"]);
        // Quotes with a space at an end, or with a mark that no path has.
        assert_eq!(texts(r#"" a.md""#), ["a.md"]);
        assert_eq!(texts(r#""a*b.md""#), ["b.md"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_web_address_or_a_network_path_is_not_marked() {
        for line in [
            "https://github.com/x/y/blob/main/README.md",
            "see http://example.com/a.md.",
            "file:///C:/work/a.md",
            r"\\server\share\a.md",
            "//server/share/a.md",
            r#""\\server\share\a b.md""#,
            r#""https://example.com/a b.md""#,
        ] {
            assert_eq!(texts(line), Vec::<String>::new(), "{line}");
        }
        // A drive in quotes is fine; a second colon is not.
        assert_eq!(texts(r#""C:\a.md""#), [r"C:\a.md"]);
        assert_eq!(texts(r#""C:\a:b.md""#), ["b.md"]);
    }

    #[test]
    fn the_offsets_count_as_the_window_counts() {
        let line = "ok \u{1F600} d\u{00e9}j\u{00e0}/pl\u{00e4}n.md end";
        let found = find(line);
        assert_eq!(found.len(), 1);
        let utf16: Vec<u16> = line.encode_utf16().collect();
        let cut = String::from_utf16(&utf16[found[0].start..found[0].end]).unwrap();
        assert_eq!(cut, "d\u{00e9}j\u{00e0}/pl\u{00e4}n.md");
        assert_eq!(cut, found[0].text);
        // The emoji is two units: the path starts at unit 6, not 5.
        assert_eq!(found[0].start, 6);

        let found = find("a.md b.md");
        assert_eq!((found[0].start, found[0].end), (0, 4));
        assert_eq!((found[1].start, found[1].end), (5, 9));
    }

    #[test]
    fn the_limits_hold() {
        let many = vec!["a.md"; 50].join(" ");
        assert_eq!(find(&many).len(), MAX_FOUND);
        let long = format!("{} a.md", "x".repeat(MAX_LINE));
        assert!(find(&long).is_empty());
        let just = format!("{} a.md", "x".repeat(MAX_LINE - 5));
        assert_eq!(texts(&just), ["a.md"]);
        // One character over the longest path.
        let deep = format!("{}ab.md", "d/".repeat((MAX_PATH - 4) / 2));
        assert_eq!(deep.chars().count(), MAX_PATH + 1);
        assert!(find(&deep).is_empty());
        let fits = format!("{}a.md", "d/".repeat((MAX_PATH - 4) / 2));
        assert_eq!(fits.chars().count(), MAX_PATH);
        assert_eq!(find(&fits).len(), 1);
    }

    #[test]
    fn control_characters_never_reach_a_path() {
        assert_eq!(texts("a\u{1b}[0mdocs/x.md"), ["0mdocs/x.md"]);
        assert_eq!(texts("\"a\u{7}b.md\""), ["b.md"]);
        for f in find("x\u{0}y.md \u{9}z.md") {
            assert!(!f.text.chars().any(char::is_control));
        }
    }

    #[test]
    fn the_types_are_the_ones_the_panel_opens() {
        let mut here: Vec<String> = TYPES.iter().map(|t| t.to_string()).collect();
        let mut there: Vec<String> = mdrender::FILE_TYPES.iter().map(|t| t.to_string()).collect();
        here.sort();
        there.sort();
        assert_eq!(here, there);
        // Every path that is found has a type that `doc` opens.
        for f in find("a.md b.MMD c.Markdown") {
            assert!(crate::doc::kind_of(&f.text).is_some(), "{}", f.text);
        }
    }
}
