//! What may leave the machine as a recipe's result: the exit code's range,
//! the caps, and the scrubber. The Terminal runs [`clean_tail`] before the
//! pipe and the Agent runs it again before the network, so both use this one
//! copy. The order is part of the contract with the Lab:
//!
//! 1. Strip ANSI and other escape sequences.
//! 2. Drop each line that still holds a control character other than a tab.
//! 3. Replace what looks like a secret with `[hidden]`.
//! 4. Keep the last 20 lines, then cut from the front, on a character
//!    boundary, to at most 2048 bytes.
//!
//! The scrub comes before the cut, so a cut never hides the name in front of
//! a secret. The patterns err wide: a false match costs a few words of
//! output. They cannot catch every secret. That is why a recipe must opt in
//! and why the approval bar says that output is sent.

use regex::{Captures, Regex};
use std::sync::LazyLock;

pub const MAX_TAIL_LINES: usize = 20;
pub const MAX_TAIL_BYTES: usize = 2048;
/// What a secret is replaced with.
pub const HIDDEN: &str = "[hidden]";

/// The exit codes the Lab takes: a signed or an unsigned 32-bit number.
pub fn exit_code_ok(code: i64) -> bool {
    (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&code)
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// Step 1. CSI, then the string sequences (OSC, DCS, SOS, PM, APC) up to
/// their end, then the short ones. A string sequence with no end on its line
/// takes the rest of the line. The 8-bit forms count too.
static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?:\x1b\[|\x{9b})[0-?]*[ -/]*[@-~]",
        r"|(?:\x1b[\]PX^_]|[\x{9d}\x{90}\x{98}\x{9e}\x{9f}])[^\x07\x1b\x{9c}\r\n]*(?:\x07|\x1b\\|\x{9c})?",
        r"|\x1b[ -/]*[0-~]",
    ))
});

/// A whole private key block. With no end it runs to the end of the text.
static KEY_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?s)-{4,5} ?BEGIN [A-Z0-9 ]*PRIVATE KEY[A-Z ]*-{4,5}.*?",
        r"(?:-{4,5} ?END [A-Z0-9 ]*PRIVATE KEY[A-Z ]*-{4,5}|\z)",
    ))
});
/// The end of a block whose start is gone: everything before it goes too.
static KEY_BLOCK_END: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?s)\A.*-{4,5} ?END [A-Z0-9 ]*PRIVATE KEY[A-Z ]*-{4,5}"));

/// `scheme://user:pass@host`. The last `@` before a slash ends the password.
static URL_LOGIN: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)([a-z][a-z0-9+.-]*://)[^\s/:@]*:[^\s/]*@"));
/// The same with a raw slash in the password. `host:80/` is a port, so the
/// part after the colon is checked.
static URL_LOGIN_SLASH: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)([a-z][a-z0-9+.-]*://)[^\s/:@]*:([^\s]*)@"));
static PORT: LazyLock<Regex> = LazyLock::new(|| re(r"^[0-9]{1,5}/"));

/// `Bearer x` or `Basic x` alone. Checked by [`looks_random`], because both
/// are also plain words.
static AUTH_WORD: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(bearer|basic)([ \t]+)([a-z0-9._~+/-]{8,}=*)"));

/// Key shapes that need no name in front.
static KEY_SHAPES: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        // GitHub
        r"gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}",
        // AWS
        r"|\b(?:AKIA|ASIA|ABIA|ACCA)[0-9A-Z]{16}\b",
        // Google: API key, access token, client secret, refresh token
        r"|AIza[A-Za-z0-9_-]{30,}|\bya29\.[A-Za-z0-9._-]{16,}",
        r"|GOCSPX-[A-Za-z0-9_-]{16,}|\b1//0[A-Za-z0-9_-]{20,}",
        // Slack: tokens, and webhook paths
        r"|\bxox[a-z]-[A-Za-z0-9-]{8,}|\bxapp-[A-Za-z0-9-]{8,}",
        r"|hooks\.slack\.com/(?:services|workflows)/[A-Za-z0-9/_-]+",
        // Stripe
        r"|\b[srp]k_(?:live|test)_[A-Za-z0-9]{8,}|\bwhsec_[A-Za-z0-9+/=]{16,}",
        // OpenAI and Anthropic
        r"|\bsk-[A-Za-z0-9_-]{20,}",
        // npm, GitLab, Hugging Face
        r"|\bnpm_[A-Za-z0-9]{30,}|\bglpat-[A-Za-z0-9_-]{16,}|\bhf_[A-Za-z0-9]{24,}",
        // JWT
        r"|\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}(?:\.[A-Za-z0-9_-]*)?",
        // The Lab: access, refresh and authorization codes
        r"|\b626[orc]-[A-Za-z0-9_-]{8,}",
    ))
});

/// The Lab's agent key, `626-<agent>-<random>`. Checked by [`looks_random`]:
/// repos are named `626-` too.
static LAB_KEY: LazyLock<Regex> = LazyLock::new(|| re(r"\b626-[A-Za-z0-9_-]{16,}"));

/// Names whose value is a secret. `_`, `-`, a space or nothing joins words.
macro_rules! secret_names {
    () => {
        concat!(
            r"authorization|passwords?|passwd|passphrase|pwd|secrets?|tokens?|credentials?",
            r"|api[_ \t-]?keys?|(?:access|account|private|secret|signing|encryption)[_ \t-]?keys?",
            r"|connection[_ \t-]?strings?|conn[_ \t-]?str|shared[_ \t-]?access[_ \t-]?signature",
        )
    };
}

/// `name = value`, `name: value` (an Authorization header too), `"name": "value"`, with any prefix or
/// suffix on the name. A quoted value goes whole. A bare value goes to the
/// end of the line, because a password may hold spaces. `::` is a path in
/// code, not an assignment. A value that is `[hidden]` already stays, so a
/// second run changes nothing.
static ASSIGNED: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"(?i)((?:",
        secret_names!(),
        r#")[a-z0-9_-]*\\?["']?\]?[ \t]*(?:=>|:=|==?|:)[ \t]*)"#,
        r#"(?:\[hidden\]|\\"[^"\n]*\\"|"(?:[^"\\\n]|\\.|"")*"|'(?:[^'\n]|'')*'|[^\s:=>][^\n]*)"#,
    ))
});

/// `--password value`, `-Token value`, `"--token", "value"`. A value that
/// is an expression goes to the end of the line.
static FLAG: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"(?i)((?:^|[\s"'\[(,=])--?[a-z0-9-]*(?:"#,
        secret_names!(),
        r#")[a-z0-9-]*(?:["'][ \t]*,[ \t]*|[ \t]+))"#,
        r#"(?:\[hidden\]|"(?:[^"\\\n]|\\.|"")*"|'(?:[^'\n]|'')*'|["'($][^\n]*|[^\s-][^\s]*)"#,
    ))
});

/// Names that are plain words too, so only an exact form counts: `pass=`,
/// `DB_PASS =`, npm's `_auth=`, and a cookie header. To the end of the line.
static SHORT_NAMES: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r#"(?i)((?:\b|_)(?:pass|_auth)["']?\]?[ \t]*=[ \t]*|\b(?:set-)?cookie["']?[ \t]*:[ \t]*)"#,
        r"(?:\[hidden\]|[^\s=>][^\n]*)",
    ))
});

/// The signature in a signed link (Azure `sig`, AWS and Google
/// `X-..-Signature`): with it, the link alone opens the file.
static LINK_SIGNATURE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?i)([?&;](?:sig|signature|x-[a-z]+-signature)=)[^&\s"']+"#));

/// `curl -u name:password`, also `--user`.
static USER_FLAG: LazyLock<Regex> =
    LazyLock::new(|| re(r#"((?:^|\s)(?:-u|--user)[ \t=]*["']?[^\s:"']+:)[^\s"']+"#));

/// Not a plain word: it holds a digit, ends in `=`, has a capital after its
/// first letter, or is very long.
fn looks_random(s: &str) -> bool {
    s.len() >= 32
        || s.ends_with('=')
        || s.bytes().any(|b| b.is_ascii_digit())
        || (s.bytes().skip(1).any(|b| b.is_ascii_uppercase())
            && s.bytes().any(|b| b.is_ascii_lowercase()))
}

/// Step 3, on the whole text, so a block across lines is one match. Named
/// values go before the key shapes, so a key inside a longer value does not
/// leave the rest of that value behind.
fn hide_secrets(text: &str) -> String {
    let t = KEY_BLOCK.replace_all(text, HIDDEN);
    let t = KEY_BLOCK_END.replace(&t, HIDDEN);
    let t = URL_LOGIN.replace_all(&t, format!("${{1}}{HIDDEN}@"));
    let t = URL_LOGIN_SLASH.replace_all(&t, |c: &Captures| {
        if PORT.is_match(&c[2]) {
            c[0].to_owned()
        } else {
            format!("{}{HIDDEN}@", &c[1])
        }
    });
    let t = ASSIGNED.replace_all(&t, format!("${{1}}{HIDDEN}"));
    let t = FLAG.replace_all(&t, format!("${{1}}{HIDDEN}"));
    let t = SHORT_NAMES.replace_all(&t, format!("${{1}}{HIDDEN}"));
    let t = LINK_SIGNATURE.replace_all(&t, format!("${{1}}{HIDDEN}"));
    let t = USER_FLAG.replace_all(&t, format!("${{1}}{HIDDEN}"));
    let t = KEY_SHAPES.replace_all(&t, HIDDEN);
    let t = LAB_KEY.replace_all(&t, |c: &Captures| {
        if looks_random(&c[0][4..]) {
            HIDDEN.to_owned()
        } else {
            c[0].to_owned()
        }
    });
    let t = AUTH_WORD.replace_all(&t, |c: &Captures| {
        if looks_random(&c[3]) {
            format!("{}{}{HIDDEN}", &c[1], &c[2])
        } else {
            c[0].to_owned()
        }
    });
    t.into_owned()
}

/// Step 4.
fn cap(text: &str) -> &str {
    let mut from = 0;
    if let Some((at, _)) = text.rmatch_indices('\n').nth(MAX_TAIL_LINES - 1) {
        from = at + 1;
    }
    from = from.max(text.len().saturating_sub(MAX_TAIL_BYTES));
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

/// The four steps. The result meets every limit of the Lab: at most 20 lines
/// and 2048 bytes, lines end with `\n`, and no control character but a tab.
pub fn clean_tail(raw: &str) -> String {
    let stripped = ESCAPES.replace_all(raw, "");
    let lines: Vec<&str> = stripped
        .lines()
        // A CR at the end is part of the line's end.
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.chars().any(|c| c.is_control() && c != '\t'))
        .collect();
    cap(&hide_secrets(&lines.join("\n"))).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters and digits that look like a key body. Every secret in these
    /// tests is put together at run time: the repo's secret scan must find
    /// no key shape in a source file.
    fn body(n: usize) -> String {
        "Zk7Qw2Xv9Rt4Yb8Nc3Md6".chars().cycle().take(n).collect()
    }

    fn join(parts: &[&str]) -> String {
        parts.concat()
    }

    /// `secret` is gone, something was hidden, and a second run (the
    /// Agent's) changes nothing.
    fn hides(text: &str, secret: &str) -> String {
        assert!(text.contains(secret), "the test is wrong: {text}");
        let out = clean_tail(text);
        assert!(!out.contains(secret), "{secret:?} is still in {out:?}");
        assert!(out.contains(HIDDEN), "{out:?}");
        assert_eq!(clean_tail(&out), out, "a second run changed it");
        out
    }

    #[test]
    fn key_shapes_need_no_name() {
        let b = body(40);
        let upper = b.to_uppercase();
        for secret in [
            join(&["gh", "p_", &b[..36]]),
            join(&["gh", "o_", &b[..36]]),
            join(&["gh", "s_", &b[..36]]),
            join(&["github", "_pat_", &b[..22], "_", &b]),
            join(&["AK", "IA", &upper[..16]]),
            join(&["AS", "IA", &upper[..16]]),
            join(&["AI", "za", &b[..35]]),
            join(&["ya", "29.", &b]),
            join(&["GOC", "SPX-", &b[..28]]),
            join(&["xo", "xb-1234567890-", &b[..24]]),
            join(&["xo", "xp-1234567890-", &b[..24]]),
            join(&["xa", "pp-1-", &b[..24]]),
            join(&["hooks.slack", ".com/services/T0/B0/", &b[..24]]),
            join(&["s", "k_live_", &b[..24]]),
            join(&["r", "k_test_", &b[..24]]),
            join(&["wh", "sec_", &b[..32]]),
            join(&["s", "k-", &b]),
            join(&["s", "k-proj-", &b]),
            join(&["s", "k-ant-api03-", &b]),
            join(&["np", "m_", &b[..36]]),
            join(&["ey", "J", &b[..20], ".ey", "J", &b[..20], ".", &b]),
            join(&["626", "-claude-duet-", &b[..32].to_lowercase()]),
            join(&["626", "o-", &b]),
            join(&["626", "r-", &b]),
        ] {
            let out = hides(&format!("before {secret} after"), &secret);
            assert_eq!(out, format!("before {HIDDEN} after"));
            hides(&format!("x='{secret}'"), &secret);
        }
    }

    #[test]
    fn bearer_and_basic_values() {
        let b = body(24);
        hides(&format!("> Authorization: Bearer {b}"), &b);
        hides(&format!("authorization: Basic {b}=="), &b);
        hides(&format!("curl -H \"Authorization: token {b}\" x"), &b);
        hides(&format!("{{\"authorization\":\"Bearer {b}\"}}"), &b);
        hides(&format!("Proxy-Authorization: Basic {b}"), &b);
        hides(&format!("sent Bearer {b} to it"), &b);
        hides(&format!("sent basic {b}= to it"), &b);
        // Every part of a Digest header goes, quoted parts too.
        hides(
            "Authorization: Digest username=\"me\", response=\"f00d\"",
            "f00d",
        );
    }

    #[test]
    fn values_with_a_telling_name() {
        let v = "hunter2!x";
        for name in [
            "password",
            "Password",
            "DB_PASSWORD",
            "passwd",
            "pwd",
            "passphrase",
            "secret",
            "SECRET_KEY",
            "token",
            "GITHUB_TOKEN",
            "api_key",
            "apiKey",
            "API key",
            "x-api-key",
            "access_key",
            "aws_secret_access_key",
            "client_secret",
            "clientSecret",
            "connection string",
            "ConnectionString",
            "AccountKey",
            "SharedAccessKey",
        ] {
            for text in [
                format!("{name}={v}"),
                format!("{name}: {v}"),
                format!("{name}   : {v}"),
                format!("{name} = \"{v}\""),
                format!("{name}='{v}'"),
                format!("\"{name}\": \"{v}\", \"user\": \"me\""),
                format!("{{\\\"{name}\\\":\\\"{v}\\\"}}"),
                format!("$env:{name} = '{v}'"),
                format!("config['{name}'] => \"{v}\""),
            ] {
                hides(&text, v);
            }
        }
        // The name and what is beside the value stay readable.
        assert_eq!(
            clean_tail(&format!("\"token\": \"{v}\", \"user\": \"me\"")),
            "\"token\": [hidden], \"user\": \"me\""
        );
        // A value with spaces, quotes in quotes, or no closing quote.
        hides("Password: correct horse battery", "battery");
        hides("password='it''s mine'", "mine");
        hides("password=\"a\\\"b9c\"", "b9c");
        hides("password=\"no end of it", "end");
        // A key shape at the start of a longer value.
        let key = join(&["gh", "p_", &body(36)]);
        hides(&format!("password={key}!and-more"), "and-more");
    }

    #[test]
    fn command_line_flags() {
        let v = "hunter2!x";
        for text in [
            format!("tool --password {v} --force"),
            format!("tool --password={v}"),
            format!("tool --api-key {v}"),
            format!("tool --client-secret '{v}'"),
            format!("tool -Token {v}"),
            format!("tool /password:{v}"),
            format!("[\"--token\", \"{v}\"]"),
            format!("x -Password (ConvertTo-SecureString '{v}' -AsPlainText)"),
        ] {
            hides(&text, v);
        }
        assert_eq!(
            clean_tail("tool --token abc --force"),
            "tool --token [hidden] --force"
        );
    }

    #[test]
    fn short_names_cookies_signed_links_and_user_flags() {
        let b = body(24);
        for text in [
            format!("DB_PASS={b}"),
            format!("$env:SMTP_PASS = '{b} x'"),
            format!("pass={b}"),
            format!("\"DB_PASS\" = \"{b}\""),
            format!("//registry.example/:_auth={b}"),
            format!("Set-Cookie: sid={b}; Path=/"),
            format!("cookie: a=1; b={b}"),
            format!("https://x.example/a?sv=2024&sig={b}%3D&se=2"),
            format!("https://x.example/a?X-Amz-Signature={b}"),
            format!("curl -u me:{b} https://x.example"),
            format!("curl --user \"me:{b}\" https://x.example"),
            join(&["gl", "pat-", &b]),
            join(&["h", "f_", &body(34)]),
        ] {
            hides(&text, &b);
        }
        for text in [
            "tests pass: 3",
            "12 pass, 0 fail",
            "bypass the cache",
            "cookies: 4 set",
            "git push -u origin main",
            "https://x.example/?a=1&design=2",
        ] {
            assert_eq!(clean_tail(text), text);
        }
    }

    #[test]
    fn logins_in_urls() {
        assert_eq!(
            hides("git clone https://me:pa55@example.com/x.git", "pa55"),
            "git clone https://[hidden]@example.com/x.git"
        );
        hides("postgres://app:p@ss@db:5432/main", "p@ss");
        hides("redis://:pa55@localhost:6379", "pa55");
        hides("postgres://app:a/b9@db/main", "a/b9");
    }

    #[test]
    fn connection_strings() {
        let b = body(43);
        hides(
            &format!("AccountName=x;AccountKey={b}=;EndpointSuffix=core"),
            &b,
        );
        hides(
            &format!("Endpoint=sb://x/;SharedAccessKeyName=Root;SharedAccessKey={b}="),
            &b,
        );
        hides("Server=db;User Id=sa;Password=pa 55;Encrypt=true", "pa 55");
    }

    fn key_block(kind: &str, nl: &str) -> String {
        let line = body(64);
        [
            join(&["-----BEG", "IN ", kind, "PRIV", "ATE KEY-----"]),
            line.clone(),
            line,
            "c2hvcnQ".to_owned(),
            join(&["-----E", "ND ", kind, "PRIV", "ATE KEY-----"]),
        ]
        .join(nl)
    }

    #[test]
    fn a_private_key_block_goes_whole() {
        for kind in ["", "RSA ", "EC ", "OPENSSH ", "ENCRYPTED "] {
            for nl in ["\n", "\r\n", "\\n"] {
                let text = format!("before{nl}{}{nl}after", key_block(kind, nl));
                let out = hides(&text, "c2hvcnQ");
                assert!(!out.contains(&body(64)), "{out}");
                assert!(out.contains("before") && out.contains("after"), "{out}");
            }
        }
        // No end: nothing after the start stays.
        let block = key_block("", "\n");
        let cut = &block[..block.len() - 30];
        assert_eq!(clean_tail(&format!("before\n{cut}")), "before\n[hidden]");
        // No start (it scrolled away): nothing before the end stays.
        let tail = &block[40..];
        assert_eq!(clean_tail(&format!("{tail}\nafter")), "[hidden]\nafter");
        // A certificate is public.
        let cert = block.replace(&join(&["PRIV", "ATE KEY"]), "CERTIFICATE");
        assert_eq!(clean_tail(&cert), cert);
    }

    #[test]
    fn ordinary_output_survives() {
        for text in [
            "On branch feat/token-refresh\nYour branch is up to date with 'origin/main'.",
            "\tmodified:   src/token.rs\n\tnew file:   src/secrets/mod.rs\n\tdeleted:    a b.txt",
            "46eeb24 Merge pull request #49 from someone/626-mod-launcher-widget",
            "commit 46eeb24b0c5f1e2d3c4b5a69788796a5b4c3d2e1\nAuthor: Someone <me@example.com>",
            "test tests::password_rules ... ok\ntest secrets::a::b ... ok",
            "test result: ok. 281 passed; 0 failed; 0 ignored; finished in 2.19s",
            "  --> apps\\agent\\src\\token.rs:12:5\n   |\n12 |     let x = 1;",
            "error[E0425]: cannot find value `token` in this scope",
            "   Compiling jsonwebtoken v9.2.0\n   Compiling secrecy v0.8.0",
            "> app@1.0.0 test\n> vitest run\n\n \u{2713} src/auth/token.test.ts (12 tests) 34ms",
            "Test Files  77 passed (77)\n     Tests  1545 passed (1545)\n  Start at  10:02:11",
            "npm warn deprecated glob@7.2.3: old versions are not supported",
            "The token expired, so ask for a new token. No password was needed.",
            "This is a basic authentication guide for the bearer certificates.",
            "Local:   http://localhost:3000/@vite/client",
            "https://registry.npmjs.org/@scope/pkg/-/pkg-1.0.0.tgz",
            "C:\\Users\\me\\Projects\\app\\secrets\\readme.md",
            "task-runner disk-usage 626labs-terminal 626-mod-launcher-plugins",
            "id 0b5cfe0e-6f0e-4d39-9a43-0c4f1f0f6a11 size 1,234",
            "caf\u{e9} \u{1f600}\tdone 100%",
        ] {
            assert_eq!(clean_tail(text), text);
        }
    }

    #[test]
    fn escapes_go_and_lines_with_controls_go() {
        assert_eq!(clean_tail("\x1b[1;32mok\x1b[0m done"), "ok done");
        assert_eq!(
            clean_tail("\x1b]8;;https://x\x1b\\link\x1b]8;;\x07 \x1b(Bx \x1bPq\x1b\\y"),
            "link x y"
        );
        assert_eq!(clean_tail("\u{9b}31mred\u{9d}0;t\u{9c}!"), "red!");
        assert_eq!(clean_tail("a\tb\nbad\u{8}line\nc\u{7f}\nd"), "a\tb\nd");
        assert_eq!(clean_tail("10%\r100%\nnext"), "next");
        // An escape inside a secret does not split it.
        let b = body(36);
        let key = join(&["gh", "p_", &b[..10], "\x1b[0m", &b[10..]]);
        assert_eq!(clean_tail(&key), HIDDEN);
    }

    #[test]
    fn crlf_is_a_line_end() {
        assert_eq!(clean_tail("a\r\nb\r\r\nc\r\n"), "a\nb\nc");
        assert_eq!(clean_tail("token=abc\r\nnext"), "token=[hidden]\nnext");
    }

    #[test]
    fn at_most_20_lines() {
        let lines: Vec<String> = (1..=25).map(|i| format!("line {i}")).collect();
        assert_eq!(clean_tail(&lines.join("\n")), lines[5..].join("\n"));
        assert_eq!(clean_tail(&lines[..20].join("\n")), lines[..20].join("\n"));
        assert_eq!(clean_tail(""), "");
        assert_eq!(clean_tail("\n"), "");
    }

    #[test]
    fn at_most_2048_bytes_cut_from_the_front() {
        let text = format!("{}END", "a".repeat(5000));
        let out = clean_tail(&text);
        assert_eq!(out.len(), MAX_TAIL_BYTES);
        assert!(out.ends_with("END"));
        // The cut falls inside a character: the whole character goes.
        for c in ["\u{e9}", "\u{20ac}", "\u{1f600}"] {
            for pad in 0..4 {
                let text = format!("{}{}", c.repeat(2000), "x".repeat(pad));
                let out = clean_tail(&text);
                assert!(out.len() <= MAX_TAIL_BYTES);
                assert!(out.len() > MAX_TAIL_BYTES - c.len());
                assert!(text.ends_with(&out));
            }
        }
    }

    #[test]
    fn a_secret_is_hidden_before_the_cut_can_hide_its_name() {
        // The name falls outside the last 2048 bytes, the value inside.
        let value = "q".repeat(2000);
        let text = format!("password={value}{}", "r".repeat(40));
        assert!(text.len() > MAX_TAIL_BYTES);
        assert_eq!(clean_tail(&text), "password=[hidden]");
        // And the start of a key block falls outside the last 20 lines.
        let mut block: Vec<String> = key_block("", "\n").lines().map(str::to_owned).collect();
        for _ in 0..30 {
            block.insert(1, body(64));
        }
        assert_eq!(clean_tail(&block.join("\n")), HIDDEN);
    }

    #[test]
    fn the_result_always_meets_the_limits() {
        // Short values grow when hidden: the caps come after that.
        let text = "pwd=a\n".repeat(400);
        let out = clean_tail(&text);
        assert!(out.lines().count() <= MAX_TAIL_LINES && out.len() <= MAX_TAIL_BYTES);
        let wide = format!("{}\n", "pwd='a' ".repeat(40)).repeat(30);
        let out = clean_tail(&wide);
        assert!(out.lines().count() <= MAX_TAIL_LINES && out.len() <= MAX_TAIL_BYTES);
        assert_eq!(clean_tail(&out).len(), out.len());
    }

    #[test]
    fn exit_codes_are_32_bit() {
        for ok in [0, 1, -1, 3, i64::from(i32::MIN), i64::from(u32::MAX)] {
            assert!(exit_code_ok(ok), "{ok}");
        }
        for bad in [i64::from(i32::MIN) - 1, i64::from(u32::MAX) + 1, i64::MAX] {
            assert!(!exit_code_ok(bad), "{bad}");
        }
    }
}
