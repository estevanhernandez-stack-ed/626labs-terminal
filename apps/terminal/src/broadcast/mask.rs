//! The mask of broadcast mode, for one piece of text.
//!
//! [`mask_text`] puts a mask in place of each part of the text that must not
//! reach a live stream, and keeps the display width of every part, so a
//! line that a program drew still lines up. A part is one of:
//!
//! - a name on the person's alias list (exact, without letter case, a whole
//!   word, the longest name first): it shows as the alias's `show` text,
//!   padded with spaces or cut to the width, or as dots with no `show`;
//! - a file path (a drive letter, a network path, a run with a backslash,
//!   `~/`, `/Users/`, `/home/`), a web address (`scheme://...`), an email
//!   address, an IPv4 address or a run of 7 or more digits;
//! - a secret shape: the ones that `.claude/hooks/pre-commit-secret-scan.sh`
//!   looks for, plus a few more (see [`SECRET_SHAPES`]).
//!
//! Everything but an alias shows as `•`, one for each cell. An alias wins
//! over the other patterns where they meet: the alias shows as its own
//! words, and the rest of the match is still dots.
//!
//! The mask works on text only. Escape sequences are the stream filter's
//! business (`stream.rs`), and it never hands one to this function.

use regex::Regex;
use std::sync::LazyLock;

/// The mask character. One for each cell of the text it hides.
pub const DOT: char = '\u{2022}';

/// One name on the person's alias list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The name to hide, as it is written (letter case is ignored).
    pub name: String,
    /// What shows in its place. None or empty: dots.
    pub show: Option<String>,
}

/// The alias list, ready to match. Longest name first.
#[derive(Debug, Default)]
pub struct Aliases {
    list: Vec<Alias>,
    find: Option<Regex>,
}

impl Aliases {
    /// No aliases.
    #[cfg(test)]
    pub fn none() -> Self {
        Self::default()
    }

    /// The list, ready to match. Names that are empty or only spaces are
    /// left out.
    pub fn new(list: Vec<Alias>) -> Self {
        let mut list: Vec<Alias> = list
            .into_iter()
            .filter(|a| !a.name.trim().is_empty())
            .collect();
        // The longest first: the regex takes the first branch that matches.
        list.sort_by(|a, b| b.name.chars().count().cmp(&a.name.chars().count()));
        if list.is_empty() {
            return Self::default();
        }
        let branches: Vec<String> = list
            .iter()
            .map(|a| format!("({})", regex::escape(&a.name)))
            .collect();
        let find = Regex::new(&format!("(?i){}", branches.join("|"))).ok();
        Self { list, find }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The names, for a partial match at the end of a piece of text
    /// (`stream.rs`).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|a| a.name.as_str())
    }

    fn show(&self, i: usize) -> Option<&str> {
        self.list
            .get(i)
            .and_then(|a| a.show.as_deref())
            .filter(|s| !s.is_empty())
    }
}

/// What a span of the text shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Dots, one for each cell.
    Dots,
    /// The alias with this place in the list.
    Alias(usize),
}

/// A part of the text to hide, by byte offsets. Spans do not overlap and are
/// in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// What may not stand in a path: the end of a word, a quote, and the signs
/// that a shell prompt or a redirection puts after a path.
const NOT_IN_PATH: &str = r#"[^\s"'<>|*?`]"#;

/// Paths, addresses and numbers.
static PLACES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        // A web address, or any `scheme://`.
        re(r#"(?i)\b[a-z][a-z0-9+.\-]*://[^\s"'<>`]*"#),
        // A drive path: `C:\` or `C:/`.
        re(&format!(r"[A-Za-z]:[\\/]{NOT_IN_PATH}*")),
        // A network path: `\\server\share`.
        re(&format!(r"\\\\[^\s\\/]{NOT_IN_PATH}*")),
        // A run with a backslash between two name characters: the rest of
        // a Windows path after a space (`Program Files\...`).
        re(&format!(
            r"{NOT_IN_PATH}*[A-Za-z0-9_.$~\-]\\[A-Za-z0-9_.$~\-]{NOT_IN_PATH}*"
        )),
        // A home folder on Unix, also as Git Bash and WSL write a Windows one
        // (`/c/Users/...`, `/mnt/c/Users/...`).
        re(&format!(
            r"(?i)(?:/mnt)?(?:/[a-z])?/(?:users|home)/{NOT_IN_PATH}*"
        )),
        re(&format!(r"~/{NOT_IN_PATH}*")),
        // An email address.
        re(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}"),
        // An IPv4 address.
        re(r"\b(?:[0-9]{1,3}\.){3}[0-9]{1,3}\b"),
        // A run of 7 or more digits: an account id, a phone number.
        re(r"[0-9]{7,}"),
    ]
});

/// The secret shapes. The first five are the shapes of the repo's secret
/// scan (`.claude/hooks/pre-commit-secret-scan.sh`), some made wider: the
/// scan must not stop a good commit, the mask must not miss a key. Each is
/// built from pieces, so this file does not match the scan itself.
static SECRET_SHAPES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let key_word = ["PRIVATE", " KEY-----"].concat();
    vec![
        // The first line of a private key block.
        re(&format!("-----BEGIN [A-Z ]*{key_word}")),
        // GitHub tokens.
        re(concat!(
            r"\b(?:gh[pousr]_",
            r"[A-Za-z0-9]{36,}|github_pat_",
            r"[A-Za-z0-9_]{50,})\b"
        )),
        // AWS access key ids.
        re(concat!(r"\b(?:AKIA|ASIA)", r"[0-9A-Z]{16}\b")),
        // A bearer value.
        re(concat!(r"(?i)bearer\s+", r"[A-Za-z0-9._~+/=\-]{20,}")),
        // A named value: `token = "..."`, `password: ...`.
        re(concat!(
            r#"(?i)(?:api[_\-]?key|secret|token|passw(?:or)?d)["']?\s*[:=]\s*["']?"#,
            r"[A-Za-z0-9._~+/=\-]{8,}"
        )),
        // More than the scan: API keys with a `sk-` start (Anthropic,
        // OpenAI) and Slack tokens.
        re(concat!(r"\bsk-", r"[A-Za-z0-9_\-]{20,}")),
        re(concat!(r"\bxox[abprs]-", r"[A-Za-z0-9\-]{10,}")),
    ]
});

/// A long run that looks random: the body of a key block, a token with no
/// known start. It must hold a letter and a digit, so a rule line or a word
/// is not one.
static RANDOM_RUN: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z0-9+/=_\-]{32,}"));

fn looks_random(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic())
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The alias matches in `text`, whole words only.
fn alias_spans(text: &str, aliases: &Aliases) -> Vec<Span> {
    let Some(find) = &aliases.find else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for caps in find.captures_iter(text) {
        let Some(m) = caps.get(0) else { continue };
        let before = text[..m.start()].chars().next_back();
        let after = text[m.end()..].chars().next();
        let first = m.as_str().chars().next();
        let last = m.as_str().chars().next_back();
        // A word edge is needed only where the name itself starts or ends
        // with a word character.
        if before.is_some_and(is_word_char) && first.is_some_and(is_word_char) {
            continue;
        }
        if after.is_some_and(is_word_char) && last.is_some_and(is_word_char) {
            continue;
        }
        let Some(i) = (1..caps.len()).find(|&i| caps.get(i).is_some()) else {
            continue;
        };
        out.push(Span {
            start: m.start(),
            end: m.end(),
            kind: Kind::Alias(i - 1),
        });
    }
    out
}

/// The parts of `text` to hide, in order and with no overlap.
pub fn spans(text: &str, aliases: &Aliases) -> Vec<Span> {
    let names = alias_spans(text, aliases);
    let mut hide = vec![false; text.len()];
    let mut mark = |s: usize, e: usize| hide[s..e].iter_mut().for_each(|h| *h = true);
    for p in PLACES.iter().chain(SECRET_SHAPES.iter()) {
        for m in p.find_iter(text) {
            mark(m.start(), m.end());
        }
    }
    for m in RANDOM_RUN.find_iter(text) {
        if looks_random(m.as_str()) {
            mark(m.start(), m.end());
        }
    }
    for n in &names {
        hide[n.start..n.end].iter_mut().for_each(|h| *h = false);
    }
    let mut out = names;
    let mut i = 0;
    while i < text.len() {
        if !hide[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < text.len() && hide[i] {
            i += 1;
        }
        out.push(Span {
            start,
            end: i,
            kind: Kind::Dots,
        });
    }
    out.sort_by_key(|s| s.start);
    // A match can end inside a character only by a pattern bug; widen it to
    // the whole character, so the text is never cut there.
    for s in &mut out {
        while !text.is_char_boundary(s.start) {
            s.start -= 1;
        }
        while !text.is_char_boundary(s.end) {
            s.end += 1;
        }
    }
    out
}

/// The cells a character takes in the window: 0, 1 or 2. Close to the
/// Unicode 11 widths that a tab uses (`wideEmoji` in `ui/main.js`): marks
/// that join the character before take none, East Asian wide letters and
/// the emoji blocks take two. A mask that is a cell off for a rare
/// character only moves the rest of that line.
pub fn char_width(c: char) -> usize {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        return 0;
    }
    if u < 0x300 {
        return 1;
    }
    const ZERO: &[(u32, u32)] = &[
        (0x0300, 0x036f),
        (0x0483, 0x0489),
        (0x0591, 0x05bd),
        (0x0610, 0x061a),
        (0x064b, 0x065f),
        (0x0e31, 0x0e31),
        (0x0e34, 0x0e3a),
        (0x1ab0, 0x1aff),
        (0x1dc0, 0x1dff),
        (0x200b, 0x200f),
        (0x2028, 0x202e),
        (0x2060, 0x2064),
        (0x20d0, 0x20ff),
        (0xfe00, 0xfe0f),
        (0xfe20, 0xfe2f),
        (0xfeff, 0xfeff),
        (0x1f3fb, 0x1f3ff),
        (0xe0000, 0xe0fff),
    ];
    const WIDE: &[(u32, u32)] = &[
        (0x1100, 0x115f),
        (0x231a, 0x231b),
        (0x2329, 0x232a),
        (0x23e9, 0x23ec),
        (0x23f0, 0x23f0),
        (0x23f3, 0x23f3),
        (0x25fd, 0x25fe),
        (0x2614, 0x2615),
        (0x2648, 0x2653),
        (0x267f, 0x267f),
        (0x2693, 0x2693),
        (0x26a1, 0x26a1),
        (0x26aa, 0x26ab),
        (0x26bd, 0x26be),
        (0x26c4, 0x26c5),
        (0x26ce, 0x26ce),
        (0x26d4, 0x26d4),
        (0x26ea, 0x26ea),
        (0x26f2, 0x26f3),
        (0x26f5, 0x26f5),
        (0x26fa, 0x26fa),
        (0x26fd, 0x26fd),
        (0x2705, 0x2705),
        (0x270a, 0x270b),
        (0x2728, 0x2728),
        (0x274c, 0x274c),
        (0x274e, 0x274e),
        (0x2753, 0x2755),
        (0x2757, 0x2757),
        (0x2795, 0x2797),
        (0x27b0, 0x27b0),
        (0x27bf, 0x27bf),
        (0x2b1b, 0x2b1c),
        (0x2b50, 0x2b50),
        (0x2b55, 0x2b55),
        (0x2e80, 0x303e),
        (0x3041, 0x33ff),
        (0x3400, 0x4dbf),
        (0x4e00, 0x9fff),
        (0xa000, 0xa4cf),
        (0xa960, 0xa97f),
        (0xac00, 0xd7a3),
        (0xf900, 0xfaff),
        (0xfe10, 0xfe19),
        (0xfe30, 0xfe6f),
        (0xff00, 0xff60),
        (0xffe0, 0xffe6),
        (0x16fe0, 0x18aff),
        (0x1b000, 0x1b2ff),
        (0x1f004, 0x1f004),
        (0x1f0cf, 0x1f0cf),
        (0x1f18e, 0x1f18e),
        (0x1f191, 0x1f19a),
        (0x1f200, 0x1f251),
        (0x1f300, 0x1f320),
        (0x1f32d, 0x1f335),
        (0x1f337, 0x1f37c),
        (0x1f37e, 0x1f393),
        (0x1f3a0, 0x1f3ca),
        (0x1f3cf, 0x1f3d3),
        (0x1f3e0, 0x1f3f0),
        (0x1f3f4, 0x1f3f4),
        (0x1f3f8, 0x1f43e),
        (0x1f440, 0x1f440),
        (0x1f442, 0x1f4fc),
        (0x1f4ff, 0x1f53d),
        (0x1f54b, 0x1f54e),
        (0x1f550, 0x1f567),
        (0x1f57a, 0x1f57a),
        (0x1f595, 0x1f596),
        (0x1f5a4, 0x1f5a4),
        (0x1f5fb, 0x1f64f),
        (0x1f680, 0x1f6c5),
        (0x1f6cc, 0x1f6cc),
        (0x1f6d0, 0x1f6d2),
        (0x1f6d5, 0x1f6d7),
        (0x1f6eb, 0x1f6ec),
        (0x1f6f4, 0x1f6fc),
        (0x1f7e0, 0x1f7eb),
        (0x1f90c, 0x1f93a),
        (0x1f93c, 0x1f945),
        (0x1f947, 0x1f9ff),
        (0x1fa70, 0x1faff),
        (0x20000, 0x2fffd),
        (0x30000, 0x3fffd),
    ];
    let within = |table: &[(u32, u32)]| {
        table
            .binary_search_by(|&(lo, hi)| {
                if hi < u {
                    std::cmp::Ordering::Less
                } else if lo > u {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    };
    if within(ZERO) || u == 0x200d {
        0
    } else if within(WIDE) {
        2
    } else {
        1
    }
}

/// The cells a piece of text takes.
pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// `n` dots.
pub fn dots(n: usize) -> String {
    std::iter::repeat_n(DOT, n).collect()
}

/// What an alias shows in a place `cells` wide: its own words, padded with
/// spaces or cut, or dots when it has none.
pub fn fit(show: Option<&str>, cells: usize) -> String {
    let Some(show) = show else {
        return dots(cells);
    };
    let mut out = String::new();
    let mut used = 0;
    for c in show.chars() {
        let w = char_width(c);
        if w == 0 || used + w > cells {
            if used + w > cells {
                break;
            }
            continue;
        }
        out.push(c);
        used += w;
    }
    out.extend(std::iter::repeat_n(' ', cells - used));
    out
}

/// What the span `s` of `text` shows.
pub fn replacement(text: &str, s: &Span, aliases: &Aliases) -> String {
    let cells = width(&text[s.start..s.end]);
    match s.kind {
        Kind::Dots => dots(cells),
        Kind::Alias(i) => fit(aliases.show(i), cells),
    }
}

/// `text` with every part that must not reach a stream masked, each part as
/// wide as before.
pub fn mask_text(text: &str, aliases: &Aliases) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for s in spans(text, aliases) {
        out.push_str(&text[at..s.start]);
        out.push_str(&replacement(text, &s, aliases));
        at = s.end;
    }
    out.push_str(&text[at..]);
    out
}

/// `text` masked one character at a time: each character with what shows
/// in its place (an alias's words go with its first character, and the rest
/// of the alias shows nothing). Joined, the second parts are [`mask_text`].
pub fn mask_chars(text: &str, aliases: &Aliases) -> Vec<(char, String)> {
    let spans = spans(text, aliases);
    let mut si = 0;
    text.char_indices()
        .map(|(p, c)| {
            while si < spans.len() && spans[si].end <= p {
                si += 1;
            }
            let shown = match spans.get(si).filter(|s| s.start <= p) {
                None => c.to_string(),
                Some(s) => match s.kind {
                    Kind::Dots => dots(char_width(c)),
                    Kind::Alias(_) if p == s.start => replacement(text, s, aliases),
                    Kind::Alias(_) => String::new(),
                },
            };
            (c, shown)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Aliases {
        Aliases::none()
    }

    /// The text masked with no aliases.
    fn m(text: &str) -> String {
        mask_text(text, &none())
    }

    /// `secret` inside `text` is masked, and the rest stays.
    fn hides(text: &str, secret: &str) {
        let out = m(text);
        assert!(!out.contains(secret), "{secret:?} shows in {out:?}");
        assert_eq!(width(&out), width(text), "width changed: {out:?}");
    }

    fn keeps(text: &str) {
        assert_eq!(m(text), text);
    }

    fn alias(name: &str, show: Option<&str>) -> Alias {
        Alias {
            name: name.to_owned(),
            show: show.map(str::to_owned),
        }
    }

    // Fake values, built at run time so the secret scan finds nothing.
    fn body(n: usize) -> String {
        "aB3".chars().cycle().take(n).collect()
    }

    #[test]
    fn windows_paths() {
        hides(
            r"PS C:\Users\example\Projects> ",
            r"C:\Users\example\Projects",
        );
        assert_eq!(m(r"PS C:\Users\example> "), format!("PS {}> ", dots(16)));
        hides(
            r"open C:/Users/example/notes.txt now",
            "C:/Users/example/notes.txt",
        );
        hides(r"share \\server\share\file.txt", r"\\server\share\file.txt");
        hides(r"in Program Files\Tool\x.exe", r"Files\Tool\x.exe");
        assert!(m(r"in Program Files\Tool\x.exe").starts_with("in Program "));
        keeps("time 10:30 left");
        keeps("a \\ b");
        keeps("echo hello world");
    }

    #[test]
    fn unix_paths() {
        hides("cd ~/projects/x", "~/projects/x");
        hides("at /Users/example/x", "/Users/example/x");
        hides("at /home/example/x", "/home/example/x");
        hides("git bash /c/Users/example/x", "/c/Users/example/x");
        hides("wsl /mnt/c/Users/example/x", "/mnt/c/Users/example/x");
        keeps("see /usr/bin and ~ alone");
        keeps("a/b/c relative");
    }

    #[test]
    fn web_addresses() {
        hides(
            "go to https://example.com/a?b=c now",
            "https://example.com/a?b=c",
        );
        hides("ssh://git@example.com:22/x", "ssh://git@example.com:22/x");
        keeps("a colon: then // a comment");
    }

    #[test]
    fn email_addresses() {
        hides(
            "mail someone.else+x@example.co.uk today",
            "someone.else+x@example.co.uk",
        );
        keeps("an @ sign and user@ alone");
        keeps("@mention here");
    }

    #[test]
    fn ipv4_addresses() {
        hides("host 192.168.1.20 up", "192.168.1.20");
        keeps("version 1.2.3 out");
    }

    #[test]
    fn long_digit_runs() {
        hides("account 12345678 here", "12345678");
        keeps("code 123456 is six");
        keeps("year 2026 ok");
    }

    #[test]
    fn secret_shapes() {
        let gh = ["gh", "p_", &body(36)].concat();
        hides(&format!("token {gh} end"), &gh);
        let pat = ["github", "_pat_", &body(50)].concat();
        hides(&format!("x {pat}"), &pat);
        let aws = ["AK", "IA", "ABCDEFGHIJKLMNOP"].concat();
        hides(&format!("id {aws} end"), &aws);
        let bearer = body(40);
        hides(&format!("Authorization: Bearer {bearer}"), &bearer);
        let named = body(24);
        hides(&format!("api_key = \"{named}\""), &named);
        hides(&format!("password: {named}"), &named);
        let sk = ["sk", "-ant-", &body(30)].concat();
        hides(&format!("key {sk}"), &sk);
        let head = ["-----BEGIN ", "RSA PRIVATE", " KEY-----"].concat();
        let out = m(&head);
        assert!(!out.contains("PRIVATE"), "{out:?}");
        let random = body(40);
        hides(&format!("blob {random} end"), &random);
        // Near misses stay.
        keeps("ghp_short and AKIA123");
        keeps("the token is ready");
        keeps("bearer of news");
        keeps("────────────────────────────────────────");
        keeps("abcdefghijklmnopqrstuvwxyzabcdefghijklmn");
    }

    #[test]
    fn width_is_kept_with_wide_characters() {
        let text = "日本 C:\\Users\\example\\日本語\\x.txt 🎉 done";
        let out = m(text);
        assert_eq!(width(&out), width(text));
        assert!(out.starts_with("日本 "));
        assert!(out.ends_with(" 🎉 done"));
        assert!(!out.contains("example"));
        // The wide letters in the path take two dots each.
        let path = "C:\\Users\\example\\日本語\\x.txt";
        assert_eq!(out, format!("日本 {} 🎉 done", dots(width(path))));
        assert_eq!(width(path), path.chars().count() + 3);
        assert_eq!(char_width('a'), 1);
        assert_eq!(char_width('日'), 2);
        assert_eq!(char_width('🎉'), 2);
        assert_eq!(char_width('\u{301}'), 0);
        assert_eq!(char_width(DOT), 1);
    }

    #[test]
    fn aliases_are_whole_words_without_case_longest_first() {
        let a = Aliases::new(vec![
            alias("Example", Some("Host")),
            alias("Example Two", Some("Guest")),
        ]);
        assert_eq!(mask_text("hi example!", &a), "hi Host   !");
        assert_eq!(
            mask_text("hi EXAMPLE two.", &a),
            format!("hi Guest{}.", " ".repeat(6))
        );
        // Not inside a longer word.
        assert_eq!(mask_text("examples", &a), "examples");
        assert_eq!(mask_text("myexample", &a), "myexample");
    }

    #[test]
    fn alias_with_no_show_is_dots_and_a_long_show_is_cut() {
        let a = Aliases::new(vec![alias("abc", None), alias("xy", Some("Longer"))]);
        assert_eq!(mask_text("abc xy", &a), format!("{} Lo", dots(3)));
        assert_eq!(fit(Some("日本"), 3), "日 ");
        assert_eq!(fit(Some(""), 2), "  ");
    }

    #[test]
    fn aliases_beat_the_other_patterns() {
        // An alias that is a run of digits and an email address.
        let a = Aliases::new(vec![
            alias("12345678", Some("Alt one")),
            alias("someone@example.com", Some("Mail")),
            alias("example", Some("Host")),
        ]);
        assert_eq!(mask_text("id 12345678.", &a), "id Alt one .");
        assert_eq!(
            mask_text("to someone@example.com", &a),
            format!("to Mail{}", " ".repeat(15))
        );
        // Inside a path the alias shows, and the rest of the path is dots.
        let out = mask_text(r"C:\Users\example\x", &a);
        assert_eq!(out, format!("{}Host   {}", dots(9), dots(2)));
    }

    #[test]
    fn the_masked_characters_join_to_the_masked_text() {
        let a = Aliases::new(vec![alias("example", Some("Host"))]);
        for text in ["hi example C:\\x 日本", "plain", ""] {
            let joined: String = mask_chars(text, &a).into_iter().map(|(_, s)| s).collect();
            assert_eq!(joined, mask_text(text, &a));
        }
    }

    #[test]
    fn empty_aliases_are_left_out() {
        let a = Aliases::new(vec![alias("  ", Some("x")), alias("", None)]);
        assert!(a.is_empty());
        assert_eq!(mask_text("a  b", &a), "a  b");
    }
}
