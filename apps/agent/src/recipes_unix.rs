//! The parts of a recipe for zsh and bash (`recipes.rs` has the rest). A
//! rendered command is typed into an interactive shell, so a text value from
//! a remote sender must reach the program as one argument, byte for byte, and
//! the shell must never read it as anything else.
//!
//! # The value
//!
//! [`quote_text`] makes a POSIX single-quoted literal: `'`, the value with
//! each `'` written as `'\''`, `'`. Inside single quotes both shells read
//! every other character as itself, the typographic quotes too.
//!
//! # The template
//!
//! Quoting is not enough on its own. A literal stays a literal only where the
//! template put it, and some builtins of zsh and bash run code that they find
//! in an argument however it was quoted (`printf '%d'`, `exit`, `test -v`,
//! `[[ -eq ]]`, `read`, `unset` and more: `x[$(command)]` is read as
//! arithmetic). [`check_template`] reads a template with a text parameter and
//! refuses all that it cannot be sure about. It is not a shell parser: what it
//! does not know, it refuses.
//!
//! A text placeholder:
//! - is a word of its own, with a space or the start before it and a space or
//!   the end after it;
//! - is outside quotes, brackets, `$( )` and backticks (the program inside a
//!   substitution gets the value as it is, but what that program prints goes
//!   back to the shell unquoted);
//! - is not the name of the command, which the shell would run;
//! - is not the file of a redirection (bash 3.2 expands the word after `>&`
//!   once more, so a quoted value runs there);
//! - is not an argument of a shell builtin that can run its argument.
//!
//! The template has, anywhere: no unclosed quote or bracket, no backslash at
//! its end, no `$'`, `<<`, `((`, `$[`, `[[` or `#` comment, no `${ }` but a
//! plain `${name}`, no `{` or `}` that is glued to a word (but `{}`), no
//! substitution inside double quotes, no quote or backslash inside backticks
//! and no `case` inside brackets.
//!
//! A template with no text parameter is the owner's own words and is not
//! read, as on Windows.
//!
//! The line is typed, so the key bindings of the person's shell act on it
//! before the shell reads a quote. A byte above 127 can be such a key and no
//! quoting stops it, so a line with one is refused (`pipe::text`).
//!
//! A program that runs its arguments as code is beyond these rules (`sh -c`,
//! `ssh`, `osascript -e`, `python -c`, `eval` inside a script of the owner):
//! the guide says to give such a program no text parameter.

use crate::recipes::{pieces, Param, ParamKind, Piece};

/// A text value as a POSIX single-quoted literal.
pub(crate) fn quote_text(v: &str) -> String {
    format!("'{}'", v.replace('\'', r"'\''"))
}

/// Stand for a text placeholder and a choice placeholder while the template
/// is read. A command holds no control character, so neither can be in one.
const TEXT: char = '\u{1}';
const CHOICE: char = '\u{2}';

const NOT_ALONE: &str =
    "a text parameter must stand alone: a space or the start before it, a space or the end after it";
const IN_QUOTES: &str = "a text parameter must be outside quotes";
const AFTER_BACKSLASH: &str = "a text parameter must not follow a backslash";
const INSIDE_BRACKETS: &str = "a text parameter must not be inside brackets or `$( )`";
const INSIDE_BACKTICKS: &str = "a text parameter must not be inside backticks";
const AS_COMMAND: &str =
    "a text parameter must not be the name of the command: the shell would run it";
const UNKNOWN_COMMAND: &str = "a text parameter needs a command that the template spells out";
const AS_FILE: &str = "a text parameter must not be the file of a redirection";
const RUNS_ARGUMENT: &str = "a text parameter cannot go to a shell builtin that can run its argument, such as printf, test or exit: call a program by its path, such as /usr/bin/printf";
const END_BACKSLASH: &str = "the command ends with a backslash";
const UNBALANCED: &str = "a quote, a backtick or a bracket is not closed";
const ANSI_C: &str = "with a text parameter the command may not use $' quoting";
const HERE_DOCUMENT: &str = "with a text parameter the command may not use <<";
const ARITHMETIC: &str = "with a text parameter the command may not use ((, $[ or [[";
const BRACES: &str = "with a text parameter the command may use ${ } only as ${name}";
const SUBSTITUTION_IN_QUOTES: &str =
    "with a text parameter the command may not use a substitution inside double quotes";
const QUOTE_IN_BACKTICKS: &str =
    "with a text parameter the command may not use a quote or a backslash inside backticks";
const GLUED_BRACE: &str = "with a text parameter a { or } must stand alone";
const COMMENT: &str = "with a text parameter the command may not use a # comment";
const CASE_IN_BRACKETS: &str = "with a text parameter the command may not use case inside brackets";

/// Words after which the next word is still the name of a command: the
/// reserved words and modifiers of the shells, and the programs that run the
/// words after them as a command. A `{` or `}` starts a new command too.
const BEFORE_A_COMMAND: [&str; 22] = [
    "!",
    "-",
    "always",
    "builtin",
    "command",
    "coproc",
    "do",
    "doas",
    "elif",
    "else",
    "env",
    "exec",
    "if",
    "nice",
    "nocorrect",
    "noglob",
    "nohup",
    "sudo",
    "then",
    "time",
    "until",
    "while",
];

/// Of those, the ones whose options can take a word of their own, as in
/// `sudo -u name program`: after an option the name is not known.
const OPTIONS_TAKE_WORDS: [&str; 5] = ["doas", "env", "exec", "nice", "sudo"];

/// Builtins and reserved words of zsh or bash that can run, evaluate or load
/// what an argument says. A test runs each builtin of both shells with a
/// hostile quoted argument and fails for one that runs it and is not here.
const RUNS_ITS_ARGUMENT: [&str; 54] = [
    ".",
    "[",
    "alias",
    "autoload",
    "bind",
    "bindkey",
    "break",
    "bye",
    "compctl",
    "compgen",
    "complete",
    "continue",
    "declare",
    "emulate",
    "enable",
    "eval",
    "exit",
    "export",
    "fc",
    "float",
    "getln",
    "getopts",
    "integer",
    "jobs",
    "let",
    "local",
    "logout",
    "mapfile",
    "print",
    "printf",
    "private",
    "r",
    "read",
    "readarray",
    "readonly",
    "repeat",
    "return",
    "sched",
    "set",
    "shift",
    "source",
    "suspend",
    "test",
    "trap",
    "typeset",
    "unset",
    "vared",
    "zcompile",
    "zformat",
    "zle",
    "zmodload",
    "zparseopts",
    "zregexparse",
    "zstyle",
];

/// The command being read: from the start or a separator to the next one.
#[derive(Debug, Default)]
struct Segment {
    /// The name of the command, with its quoting taken off.
    name: Option<String>,
    /// A word such as `command` or `sudo` came first, so its options are not
    /// the name.
    modified: bool,
    /// That word was one of [`OPTIONS_TAKE_WORDS`].
    options_take_words: bool,
    /// The next word is the file of a redirection.
    file_next: bool,
    /// Why a command before a brace or a `)` took no value.
    carried: Option<&'static str>,
}

impl Segment {
    fn word(&mut self, word: Option<String>) {
        let Some(w) = word else { return };
        if std::mem::take(&mut self.file_next) || self.name.is_some() {
            return;
        }
        if BEFORE_A_COMMAND.contains(&w.as_str()) {
            self.modified = true;
            self.options_take_words |= OPTIONS_TAKE_WORDS.contains(&w.as_str());
        } else if self.options_take_words && w.starts_with('-') {
            // What follows may belong to the option.
            self.name = Some("?".to_owned());
        } else if !(is_assignment(&w) || self.modified && w.starts_with('-')) {
            self.name = Some(w);
        }
    }

    /// The command after a brace or a bare `)`. Either can also be a plain
    /// word of the command before it, as in `eval x { y {a}`, so what that
    /// command may not take, the words after may not either.
    fn after_a_doubtful_end(&self) -> Segment {
        let named = self.name.is_some();
        Segment {
            carried: self
                .carried
                .or_else(|| self.takes_a_value().err().filter(|_| named)),
            ..Segment::default()
        }
    }

    /// May a text value be a word here?
    fn takes_a_value(&self) -> Result<(), &'static str> {
        if let Some(why) = self.carried {
            return Err(why);
        }
        if self.file_next {
            return Err(AS_FILE);
        }
        let Some(name) = self.name.as_deref() else {
            return Err(AS_COMMAND);
        };
        if RUNS_ITS_ARGUMENT.contains(&name) {
            return Err(RUNS_ARGUMENT);
        }
        // An expansion, a pattern or a choice: the shell decides what runs.
        let unknown =
            name.contains(['$', '`', '*', '?', '[', ')', TEXT, CHOICE]) || name.starts_with('{');
        if unknown {
            return Err(UNKNOWN_COMMAND);
        }
        Ok(())
    }
}

/// `name=`, `name+=` or `name[...]=`.
fn is_assignment(word: &str) -> bool {
    let Some((left, _)) = word.split_once('=') else {
        return false;
    };
    let left = left.strip_suffix('+').unwrap_or(left);
    let name = left.split_once('[').map_or(left, |(name, _)| name);
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The end of a `${name}` that starts at `at`: the place of its `}`.
fn plain_braces(chars: &[char], at: usize) -> Result<usize, &'static str> {
    let mut i = at + 2;
    while chars
        .get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
    {
        i += 1;
    }
    if i > at + 2 && chars.get(i) == Some(&'}') {
        Ok(i)
    } else {
        Err(BRACES)
    }
}

/// The place of the `"` that closes the one at `open`. The text between goes
/// into `word`.
fn double_quoted(chars: &[char], open: usize, word: &mut String) -> Result<usize, &'static str> {
    let mut i = open + 1;
    loop {
        let next = chars.get(i + 1).copied();
        match *chars.get(i).ok_or(UNBALANCED)? {
            '"' => return Ok(i),
            TEXT => return Err(IN_QUOTES),
            '`' => return Err(SUBSTITUTION_IN_QUOTES),
            '\\' => match next {
                Some(TEXT) => return Err(IN_QUOTES),
                Some(n) => {
                    word.push(n);
                    i += 1;
                }
                None => return Err(UNBALANCED),
            },
            '$' => match next {
                Some('(' | '[') => return Err(SUBSTITUTION_IN_QUOTES),
                Some('{') => {
                    i = plain_braces(chars, i)?;
                    word.push('$');
                }
                Some('$') => {
                    word.push('$');
                    i += 1;
                }
                _ => word.push('$'),
            },
            c => word.push(c),
        }
        i += 1;
    }
}

/// An open bracket.
enum Bracket {
    /// `$(`, `<(`, `>(` or `=(`: the command around it goes on after it, and
    /// the bracket is part of its word.
    Substitution(Segment, Option<String>),
    /// Any other `(`.
    Group,
}

/// Reads a template in which [`TEXT`] and [`CHOICE`] stand for the
/// placeholders.
fn read(chars: &[char]) -> Result<(), &'static str> {
    let mut segment = Segment::default();
    // The word being read, with its quoting taken off.
    let mut word: Option<String> = None;
    let mut open: Vec<Bracket> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let before = i.checked_sub(1).map(|b| chars[b]);
        match c {
            TEXT => {
                // `word` is empty after a space alone: an escaped or quoted
                // space is part of a word.
                let alone = word.is_none()
                    && matches!(before, None | Some(' '))
                    && matches!(next, None | Some(' '));
                if !alone {
                    return Err(NOT_ALONE);
                }
                if !open.is_empty() {
                    return Err(INSIDE_BRACKETS);
                }
                segment.takes_a_value()?;
                word = Some(TEXT.to_string());
            }
            ' ' => segment.word(word.take()),
            '\\' => match next {
                None => return Err(END_BACKSLASH),
                Some(TEXT) => return Err(AFTER_BACKSLASH),
                Some(n) => {
                    word.get_or_insert_default().push(n);
                    i += 1;
                }
            },
            '\'' => {
                let held = word.get_or_insert_default();
                loop {
                    i += 1;
                    match *chars.get(i).ok_or(UNBALANCED)? {
                        '\'' => break,
                        TEXT => return Err(IN_QUOTES),
                        q => held.push(q),
                    }
                }
            }
            '"' => i = double_quoted(chars, i, word.get_or_insert_default())?,
            '`' => {
                loop {
                    i += 1;
                    match *chars.get(i).ok_or(UNBALANCED)? {
                        '`' => break,
                        TEXT => return Err(INSIDE_BACKTICKS),
                        '\'' | '"' | '\\' => return Err(QUOTE_IN_BACKTICKS),
                        _ => {}
                    }
                }
                word.get_or_insert_default().push('`');
            }
            '$' => match next {
                Some('\'') => return Err(ANSI_C),
                Some('[') => return Err(ARITHMETIC),
                Some('{') => {
                    i = plain_braces(chars, i)?;
                    word.get_or_insert_default().push('$');
                }
                Some('$') => {
                    word.get_or_insert_default().push('$');
                    i += 1;
                }
                _ => word.get_or_insert_default().push('$'),
            },
            '#' if word.is_none() => return Err(COMMENT),
            // A group starts or ends a command. zsh also reads a brace that
            // is glued to a word as one, so that is refused.
            '{' | '}' => {
                let apart = |c: Option<&char>| matches!(c, None | Some(' ' | ';'));
                if word.is_none() && c == '{' && next == Some('}') && apart(chars.get(i + 2)) {
                    word = Some("{}".to_owned());
                    i += 1;
                } else if word.is_none() && apart(chars.get(i + 1)) {
                    segment = segment.after_a_doubtful_end();
                } else {
                    return Err(GLUED_BRACE);
                }
            }
            '[' if next == Some('[') => return Err(ARITHMETIC),
            '(' => {
                if next == Some('(') {
                    return Err(ARITHMETIC);
                }
                if matches!(before, Some('$' | '<' | '>' | '=')) {
                    let outer = std::mem::take(&mut segment);
                    open.push(Bracket::Substitution(outer, word.take()));
                } else {
                    segment.word(word.take());
                    segment = Segment::default();
                    open.push(Bracket::Group);
                }
            }
            ')' => {
                segment.word(word.take());
                match open.pop() {
                    Some(Bracket::Substitution(outer, held)) => {
                        segment = outer;
                        word = Some(held.unwrap_or_default() + "$");
                    }
                    // What follows a group has no name that is known here.
                    Some(Bracket::Group) => {
                        segment = Segment {
                            name: Some(")".to_owned()),
                            ..Segment::default()
                        };
                    }
                    // The end of a `case` pattern.
                    None => segment = segment.after_a_doubtful_end(),
                }
            }
            ';' | '|' => {
                segment.word(word.take());
                segment = Segment::default();
            }
            // `&>` is a redirection, which the `>` reads.
            '&' if next == Some('>') => segment.word(word.take()),
            '&' => {
                segment.word(word.take());
                segment = Segment::default();
            }
            '<' | '>' => {
                if c == '<' && next == Some('<') {
                    return Err(HERE_DOCUMENT);
                }
                // The digits of `2>` name a stream.
                let held = word.take();
                if !held
                    .as_deref()
                    .is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()))
                {
                    segment.word(held);
                }
                while matches!(chars.get(i + 1), Some('<' | '>' | '&' | '|' | '!')) {
                    if c == '<' && chars.get(i + 1) == Some(&'<') {
                        return Err(HERE_DOCUMENT);
                    }
                    i += 1;
                }
                // `<(` and `>(` are substitutions, not files.
                segment.file_next = chars.get(i + 1) != Some(&'(');
            }
            _ => word.get_or_insert_default().push(c),
        }
        if !open.is_empty() && word.as_deref() == Some("case") {
            return Err(CASE_IN_BRACKETS);
        }
        i += 1;
    }
    if open.is_empty() {
        Ok(())
    } else {
        Err(UNBALANCED)
    }
}

/// The template rules of a Mac for one command (see the module comment).
/// Called by `recipes::check_shape`, so at a save, at a load and again at
/// each render. The caller has refused control characters.
pub(crate) fn check_template(command: &str, params: &[Param]) -> Result<(), &'static str> {
    let mut masked = String::new();
    let mut has_text = false;
    for piece in pieces(command) {
        match piece {
            Piece::Lit(s) => masked.push_str(s),
            // 36 characters of hex and hyphens: one plain piece of a word.
            Piece::SessionId => masked.push('0'),
            Piece::Slot { name, .. } => {
                let text = params
                    .iter()
                    .any(|p| p.name == name && p.kind == ParamKind::Text);
                has_text |= text;
                masked.push(if text { TEXT } else { CHOICE });
            }
        }
    }
    if !has_text {
        return Ok(());
    }
    read(&masked.chars().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipes::{self, Recipe, RenderRefusal};
    use pipe::text::ShellChange;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// Both shells of an approval tab, with no start file.
    const SHELLS: [(&str, &[&str]); 2] = [
        ("/bin/zsh", &["-f", "-c"]),
        ("/bin/bash", &["--noprofile", "--norc", "-c"]),
    ];

    /// Writes the count of its arguments and then their bytes in hex, each
    /// ended by a zero byte, as two lines of `out`.
    const DUMPER: &str = "#!/bin/sh\n{ printf '%s\\n' \"$#\"; printf '%s\\0' \"$@\" | /usr/bin/xxd -p | /usr/bin/tr -d '\\n'; echo; } >> out\n";

    fn param(name: &str, kind: ParamKind) -> Param {
        Param {
            name: name.to_owned(),
            kind,
            choices: (kind == ParamKind::Choice).then(|| vec!["debug".into(), "release".into()]),
        }
    }

    /// Every placeholder of `command` as a text parameter, but `mode`, which
    /// is a choice.
    fn recipe(command: &str) -> Recipe {
        let mut params: Vec<Param> = Vec::new();
        for piece in pieces(command) {
            if let Piece::Slot { name, .. } = piece {
                if !params.iter().any(|p| p.name == name) {
                    let kind = if name == "mode" {
                        ParamKind::Choice
                    } else {
                        ParamKind::Text
                    };
                    params.push(param(name, kind));
                }
            }
        }
        Recipe {
            name: "build".to_owned(),
            title: "Build it".to_owned(),
            folder: "/Users/someone/code".to_owned(),
            command: command.to_owned(),
            params,
            admin: false,
            return_result: false,
        }
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn rule(command: &str) -> Result<(), &'static str> {
        check_template(command, &recipe(command).params)
    }

    fn two(a: &str, b: &str) -> Result<String, RenderRefusal> {
        recipes::render(&recipe("./dump {a} {b}"), &map(&[("a", a), ("b", b)]))
    }

    /// A temp folder with the dumper in it.
    fn folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let dump = dir.path().join("dump");
        fs::write(&dump, DUMPER).unwrap();
        fs::set_permissions(&dump, fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    /// Runs `script` in a shell that knows nothing of the person who runs the
    /// test, in a process group of its own.
    fn run(shell: (&str, &[&str]), dir: &Path, script: &str) {
        let mut child = Command::new(shell.0)
            .args(shell.1)
            .arg(script)
            .env_clear()
            .env("HOME", dir)
            .env("PATH", "/usr/bin:/bin")
            .env("HISTFILE", "/dev/null")
            .env("LANG", "en_US.UTF-8")
            .current_dir(dir)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the shell starts");
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("{} did not end: {script:?}", shell.0);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The calls that the dumper wrote down, each as its arguments.
    fn calls(dir: &Path) -> Vec<Vec<Vec<u8>>> {
        let text = fs::read_to_string(dir.join("out")).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines
            .chunks(2)
            .map(|call| {
                let count: usize = call[0].parse().unwrap();
                let bytes: Vec<u8> = (0..call[1].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&call[1][i..i + 2], 16).unwrap())
                    .collect();
                let mut args: Vec<Vec<u8>> = bytes.split(|b| *b == 0).map(<[u8]>::to_vec).collect();
                // The zero byte after the last argument.
                args.pop();
                assert_eq!(args.len(), count);
                args
            })
            .collect()
    }

    /// The names of the files in `dir`: an injected command would add one.
    fn files(dir: &Path) -> BTreeSet<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    fn only_the_dumper(dir: &Path) -> bool {
        files(dir) == BTreeSet::from(["dump".to_owned(), "out".to_owned()])
    }

    /// The values and their lines that the Terminal's pty test writes too.
    #[derive(serde::Deserialize)]
    struct Case {
        a: String,
        b: String,
        line: String,
    }

    fn cases() -> Vec<Case> {
        serde_json::from_str(include_str!("../tests/unix-quoting-cases.json")).unwrap()
    }

    // ---- The value, in the real shells --------------------------------

    #[test]
    fn a_value_is_a_single_quoted_literal() {
        for (value, quoted) in [
            ("", "''"),
            ("it's", r"'it'\''s'"),
            ("'", r"''\'''"),
            (r#"a'b"c"#, r#"'a'\''b"c'"#),
            (r"a\", r"'a\'"),
            ("\u{2019}\u{201C}", "'\u{2019}\u{201C}'"),
        ] {
            assert_eq!(quote_text(value), quoted, "{value:?}");
        }
    }

    /// Each value arrives as one argument with the very same bytes, and no
    /// command of its own runs.
    #[test]
    fn a_hostile_value_reaches_the_program_as_one_argument() {
        let cases = cases();
        for wanted in [
            "'",
            "''",
            r"'\''",
            r#"a'b"c"#,
            ";touch CANARY",
            "$(touch CANARY)",
            "`touch CANARY`",
            "| touch CANARY",
            "&& touch CANARY",
            "> CANARY",
            "$HOME",
            "${IFS}",
            "*",
            "~",
            "=ls",
            "a b  c",
            r"\",
            r"a\",
            r"\'",
            "\"",
            "#x",
            "%s",
        ] {
            assert!(cases.iter().any(|c| c.a == wanted), "{wanted:?}");
        }
        for case in &cases {
            assert_eq!(two(&case.a, &case.b).unwrap(), case.line, "{:?}", case.a);
        }
        for shell in SHELLS {
            for case in &cases {
                let dir = folder();
                run(shell, dir.path(), &case.line);
                let wanted = vec![vec![
                    case.a.clone().into_bytes(),
                    case.b.clone().into_bytes(),
                ]];
                assert_eq!(calls(dir.path()), wanted, "{} {:?}", shell.0, case.a);
                assert!(only_the_dumper(dir.path()), "{} {:?}", shell.0, case.a);
            }
        }
        // The longest line that may run is among them.
        assert!(cases.iter().any(|c| c.line.len() == 1023));
    }

    /// The canary is not empty talk: the same payload with no quotes runs.
    #[test]
    fn an_unquoted_payload_does_run() {
        for shell in SHELLS {
            let dir = folder();
            run(shell, dir.path(), "./dump x;touch CANARY");
            assert!(files(dir.path()).contains("CANARY"), "{}", shell.0);
        }
    }

    #[test]
    fn a_refused_value_never_becomes_a_line() {
        let long = "a".repeat(201);
        let huge = "a".repeat(900);
        for (value, why) in [
            ("a\nb", RenderRefusal::TextBadCharacter),
            ("a\rb", RenderRefusal::TextBadCharacter),
            ("a\tb", RenderRefusal::TextBadCharacter),
            ("a\0b", RenderRefusal::TextBadCharacter),
            ("a\u{1b}b", RenderRefusal::TextBadCharacter),
            ("a\u{7f}b", RenderRefusal::TextBadCharacter),
            ("a\u{85}b", RenderRefusal::TextBadCharacter),
            ("a\u{2028}b", RenderRefusal::TextBadCharacter),
            ("a\u{202E}b", RenderRefusal::TextBadCharacter),
            ("a\u{200B}b", RenderRefusal::TextBadCharacter),
            ("-x", RenderRefusal::TextArgument),
            (" --version", RenderRefusal::TextArgument),
            ("\u{2013}v", RenderRefusal::TextArgument),
            ("\u{2014}v", RenderRefusal::TextArgument),
            ("\u{2015}v", RenderRefusal::TextArgument),
            (&long, RenderRefusal::TextTooLong),
            (&huge, RenderRefusal::TextTooLong),
            ("!x", RenderRefusal::Shell(ShellChange::History)),
            ("!!", RenderRefusal::Shell(ShellChange::History)),
            ("wow!x", RenderRefusal::Shell(ShellChange::History)),
            // Only ASCII is typed: see `pipe::text::runs_as_shown`.
            ("a\u{a0}b", RenderRefusal::Shell(ShellChange::NotAscii)),
            ("caf\u{e9}", RenderRefusal::Shell(ShellChange::NotAscii)),
            ("\u{1F600}", RenderRefusal::Shell(ShellChange::NotAscii)),
            (
                "\u{2019}; touch CANARY \u{2019}",
                RenderRefusal::Shell(ShellChange::NotAscii),
            ),
            (
                "\u{201C}quoted\u{201D}",
                RenderRefusal::Shell(ShellChange::NotAscii),
            ),
            (
                "x\u{a0}\u{a0}\u{a0}touch CANARY #",
                RenderRefusal::Shell(ShellChange::NotAscii),
            ),
        ] {
            assert_eq!(two(value, "b"), Err(why), "{value:?}");
        }
        assert!(RenderRefusal::Shell(ShellChange::History)
            .words()
            .contains('!'));
        // A line over 1023 bytes, from values that are each allowed.
        let wide = "'".repeat(200);
        assert_eq!(
            two(&wide, &wide),
            Err(RenderRefusal::Shell(ShellChange::TooLong))
        );
    }

    #[test]
    fn the_line_stays_within_1023_bytes() {
        let with = |filler: usize, value: &str| {
            let r = recipe(&format!("{} {{a}}", "x".repeat(filler)));
            recipes::render(&r, &map(&[("a", value)]))
        };
        let at = |filler: usize| with(filler, "b");
        assert_eq!(at(1019).unwrap().len(), 1023);
        assert_eq!(at(1020), Err(RenderRefusal::Shell(ShellChange::TooLong)));
        // Over 2000 characters is said as before.
        assert_eq!(
            with(1996, &"b".repeat(10)),
            Err(RenderRefusal::ResultTooLong)
        );
    }

    /// Thousands of random values of the characters that a shell reads, ten
    /// to a line.
    #[test]
    fn random_values_reach_the_program_unchanged() {
        const ALPHABET: [char; 26] = [
            '\'', '"', '\\', '$', '`', ';', '|', '&', ' ', '*', '#', '~', '=', '{', '}', '(', ')',
            '<', '>', '?', '[', 'a', 'b', 'x', '%', '^',
        ];
        const LINES: usize = 400;
        // A fixed seed: a failure comes back.
        let mut seed = 0x626_626_626_u64;
        let mut roll = move |of: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % of as u64) as usize
        };
        let names: Vec<String> = (0..10).map(|i| format!("p{i}")).collect();
        let command: String = names.iter().map(|n| format!(" {{{n}}}")).collect();
        let r = recipe(&format!("./dump{command}"));
        let mut lines = Vec::new();
        let mut wanted = Vec::new();
        for _ in 0..LINES {
            let values: Vec<String> = names
                .iter()
                .map(|_| (0..roll(17)).map(|_| ALPHABET[roll(26)]).collect())
                .collect();
            let params = names.iter().cloned().zip(values.clone()).collect();
            lines.push(recipes::render(&r, &params).unwrap());
            wanted.push(
                values
                    .into_iter()
                    .map(String::into_bytes)
                    .collect::<Vec<_>>(),
            );
        }
        for shell in SHELLS {
            let dir = folder();
            for batch in lines.chunks(50) {
                run(shell, dir.path(), &batch.join("\n"));
            }
            let got = calls(dir.path());
            assert_eq!(got.len(), LINES, "{}", shell.0);
            for (at, (got, wanted)) in got.iter().zip(&wanted).enumerate() {
                assert_eq!(got, wanted, "{} {:?}", shell.0, lines[at]);
            }
            assert!(only_the_dumper(dir.path()), "{}", shell.0);
        }
    }

    // ---- The template -------------------------------------------------

    #[test]
    fn a_placeholder_in_a_place_that_is_sure_is_allowed() {
        for command in [
            "./dump {a}",
            "./dump {a} {b} done",
            "echo 'x' {a} \"y $HOME ${HOME} $$ $1\"",
            "echo \"it's\" {a}",
            r"echo a\ b \' {a}",
            "git commit -m {a}",
            "claude {a} --worktree --session-id {session-id}",
            "cargo {mode} {a}",
            "cd sub && ./dump {a}",
            "./dump {a} | grep x > out 2>&1",
            "./dump {a} &> log; echo done",
            ">out ./dump {a}",
            "FOO=1 BAR+=2 ./dump {a}",
            "if true; then ./dump {a} ; fi",
            "for f in {a} ; do echo \"$f\"; done",
            "while true; do ./dump {a} ; break; done",
            "{ ./dump {a} ; }",
            "echo $(date) {a}",
            "echo `date` {a}",
            "diff <(ls) {a}",
            "(cd sub; ls); ./dump {a}",
            "sudo /usr/bin/true {a}",
            "command -p ls {a}",
            "find . -name x -exec ls {} {a} \\;",
            "/usr/bin/printf %s {a}",
            "/bin/test -f {a}",
            "echo a#b $# {a}",
        ] {
            assert_eq!(rule(command), Ok(()), "{command}");
        }
    }

    /// The table of the rules: what is refused, and why.
    #[test]
    fn a_template_that_is_not_sure_is_refused() {
        for (command, why) in [
            // Not a word of its own.
            ("echo x{a}", NOT_ALONE),
            ("echo {a}x", NOT_ALONE),
            ("echo {a}{b}", NOT_ALONE),
            ("echo {a};ls", NOT_ALONE),
            ("echo -m={a}", NOT_ALONE),
            ("echo $in{a}", NOT_ALONE),
            ("echo ${a}", NOT_ALONE),
            (r"echo x\ {a}", NOT_ALONE),
            ("echo ' '{a}", NOT_ALONE),
            // Inside quotes.
            ("echo '{a}'", IN_QUOTES),
            ("echo \"{a}\"", IN_QUOTES),
            ("echo 'x {a} y'", IN_QUOTES),
            ("echo \"x \\\" {a}\"", IN_QUOTES),
            // After a backslash, which would escape the value's first quote.
            (r"echo \{a}", AFTER_BACKSLASH),
            (r"echo \\ \{a}", AFTER_BACKSLASH),
            // Inside brackets and backticks.
            ("echo $( ./dump {a} )", INSIDE_BRACKETS),
            ("echo <( ./dump {a} )", INSIDE_BRACKETS),
            ("( ./dump {a} )", INSIDE_BRACKETS),
            ("x=( {a} )", INSIDE_BRACKETS),
            ("echo ` ./dump {a} `", INSIDE_BACKTICKS),
            // The value as the command.
            ("{a}", AS_COMMAND),
            ("{a} --help", AS_COMMAND),
            ("cd x; {a}", AS_COMMAND),
            ("cd x && {a}", AS_COMMAND),
            ("ls | {a}", AS_COMMAND),
            ("ls & {a}", AS_COMMAND),
            ("FOO=1 {a}", AS_COMMAND),
            ("> out {a}", AS_COMMAND),
            ("if {a} ; then ls; fi", AS_COMMAND),
            ("! {a}", AS_COMMAND),
            ("sudo {a}", AS_COMMAND),
            ("command -p {a}", AS_COMMAND),
            ("{ ls ; } {a}", AS_COMMAND),
            ("sudo -u root {a}", UNKNOWN_COMMAND),
            ("env -u X ls {a}", UNKNOWN_COMMAND),
            ("exec -a x ls {a}", UNKNOWN_COMMAND),
            ("env {a}", AS_COMMAND),
            ("case x in x) {a} ;; esac", AS_COMMAND),
            // The file of a redirection.
            ("echo x > {a}", AS_FILE),
            ("echo x >& {a}", AS_FILE),
            ("echo x &> {a}", AS_FILE),
            ("echo x >> {a}", AS_FILE),
            ("echo x 2> {a}", AS_FILE),
            ("cat < {a}", AS_FILE),
            // A brace or a `)` that is only a word of the command before.
            ("eval test { : {a}", RUNS_ARGUMENT),
            ("eval x } : {a}", RUNS_ARGUMENT),
            ("eval case x in x) : {a}", RUNS_ARGUMENT),
            // A command that the template does not spell out.
            ("$TOOL {a}", UNKNOWN_COMMAND),
            ("$(which ls) {a}", UNKNOWN_COMMAND),
            ("`which ls` {a}", UNKNOWN_COMMAND),
            ("{mode} {a}", UNKNOWN_COMMAND),
            ("command {mode} {a}", UNKNOWN_COMMAND),
            ("pri?tf {a}", UNKNOWN_COMMAND),
            ("(ls) {a}", UNKNOWN_COMMAND),
            // Builtins that run what they are given.
            ("eval {a}", RUNS_ARGUMENT),
            ("trap {a} EXIT", RUNS_ARGUMENT),
            ("source {a}", RUNS_ARGUMENT),
            (". {a}", RUNS_ARGUMENT),
            ("exit {a}", RUNS_ARGUMENT),
            ("printf %s {a}", RUNS_ARGUMENT),
            (r"pr\intf %d {a}", RUNS_ARGUMENT),
            ("'printf' %d {a}", RUNS_ARGUMENT),
            ("command printf %d {a}", RUNS_ARGUMENT),
            ("builtin print {a}", RUNS_ARGUMENT),
            ("noglob test -v {a}", RUNS_ARGUMENT),
            ("[ -v {a} ]", RUNS_ARGUMENT),
            ("read {a}", RUNS_ARGUMENT),
            ("emulate sh -c {a}", RUNS_ARGUMENT),
            ("repeat {a} ls", RUNS_ARGUMENT),
            ("repeat 1 eval {a}", RUNS_ARGUMENT),
            // zsh: a command after a group, and a function.
            ("function f { eval {a} ; }", RUNS_ARGUMENT),
            ("if { true } eval {a}", RUNS_ARGUMENT),
            ("{ : ; } always { eval {a} ; }", RUNS_ARGUMENT),
            ("{ :} always { eval {a} ; }", GLUED_BRACE),
            ("true;{eval {a} }", GLUED_BRACE),
            ("echo {x,y} {a}", GLUED_BRACE),
            ("if (true) eval {a}", UNKNOWN_COMMAND),
            ("for x (1) eval {a}", UNKNOWN_COMMAND),
            ("f() eval {a}", UNKNOWN_COMMAND),
            // Constructs that are not read.
            ("echo \\", "unused"),
            ("echo {a} \\", END_BACKSLASH),
            ("echo {a} 'x", UNBALANCED),
            ("echo {a} \"x", UNBALANCED),
            ("echo {a} `x", UNBALANCED),
            ("echo {a} (x", UNBALANCED),
            ("echo {a} $(x", UNBALANCED),
            (r"echo $'x\'' {a}", ANSI_C),
            ("cat <<EOF {a}", HERE_DOCUMENT),
            ("cat <<< {a}", HERE_DOCUMENT),
            ("cat 2<<EOF {a}", HERE_DOCUMENT),
            ("echo $(( {a} ))", ARITHMETIC),
            ("(( {a} ))", ARITHMETIC),
            ("echo $[ {a} ]", ARITHMETIC),
            ("[[ {a} -eq 0 ]]", ARITHMETIC),
            ("echo ${x:- {a} }", BRACES),
            ("echo ${ {a} }", BRACES),
            ("echo ${x:-'}'} {a}", BRACES),
            ("echo \"${x:-y}\" {a}", BRACES),
            ("echo \"$(date)\" {a}", SUBSTITUTION_IN_QUOTES),
            ("echo \"`date`\" {a}", SUBSTITUTION_IN_QUOTES),
            ("echo `date '+%s'` {a}", QUOTE_IN_BACKTICKS),
            ("echo x # {a}", COMMENT),
            ("echo {a} # note", COMMENT),
            ("echo $(case x in x) ./dump {a};; esac)", CASE_IN_BRACKETS),
        ] {
            if why == "unused" {
                // No text placeholder: the template is not read.
                assert_eq!(check_template(command, &[]), Ok(()), "{command}");
                continue;
            }
            assert_eq!(rule(command), Err(why), "{command}");
        }
    }

    /// The rules hold at a save and again at a render, with a reason at the
    /// save. A template with no text parameter is not read.
    #[test]
    fn the_rules_hold_at_save_and_at_render() {
        let home = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(home.path()).unwrap();
        let policy = crate::policy::Policy {
            allowed_folders: vec![root.clone()],
            ..crate::policy::Policy::default_for(Path::new("/Users/someone"))
        };
        let mut bad = recipe("exit {a}");
        bad.folder = root.display().to_string();
        let err = recipes::checked(std::slice::from_ref(&bad), &policy).unwrap_err();
        assert_eq!((err.field, err.reason.as_str()), ("command", RUNS_ARGUMENT));
        assert!(recipes::save(&root, std::slice::from_ref(&bad), &policy).is_err());
        assert!(!root.join(recipes::RECIPES_FILE).exists());
        assert_eq!(
            recipes::render(&bad, &map(&[("a", "x")])),
            Err(RenderRefusal::BadRecipe)
        );
        let own = recipe("[[ -n x ]] && echo \"$(date)\" {mode} <<< y # note");
        assert_eq!(
            recipes::render(&own, &map(&[("mode", "debug")])).unwrap(),
            "[[ -n x ]] && echo \"$(date)\" debug <<< y # note"
        );
    }

    /// Why a place is refused although the value is quoted: the shell runs
    /// what the value says.
    #[test]
    fn a_quoted_value_still_runs_in_a_refused_place() {
        // `./evil` as a command; `path[...]` and `x[...]` as arithmetic.
        let math_zsh = "path[$(touch CANARY)]";
        let math_bash = "x[$(touch CANARY)]";
        let (zsh, bash) = (SHELLS[0], SHELLS[1]);
        for (shell, command, value) in [
            (zsh, "{a}", "./evil"),
            (bash, "{a}", "./evil"),
            (zsh, "$(/usr/bin/printf %s {a})", "./evil"),
            (bash, "$(/usr/bin/printf %s {a})", "./evil"),
            (zsh, "eval {a}", "touch CANARY"),
            (zsh, "function f { eval {a} ; }; f", "touch CANARY"),
            (zsh, "if { true } eval {a}", "touch CANARY"),
            (zsh, "{ :} always { eval {a} ; }", "touch CANARY"),
            (zsh, "true;{eval {a} }", "touch CANARY"),
            (zsh, "repeat 1 eval {a}", "touch CANARY"),
            (zsh, "if (true) eval {a}", "touch CANARY"),
            (zsh, "for x (1) eval {a}", "touch CANARY"),
            (bash, "eval {a}", "touch CANARY"),
            (zsh, "exit {a}", math_zsh),
            (zsh, "printf %d {a}", math_zsh),
            (zsh, "printf %s {a}; print -v {a} y", math_zsh),
            (zsh, "test -v {a}", math_zsh),
            (zsh, "[[ {a} -eq 0 ]]", math_zsh),
            (bash, "[[ {a} -eq 0 ]]", math_bash),
            (zsh, "unset {a}", math_zsh),
            (bash, "let {a}", math_bash),
            (bash, "read {a} <<< y", math_bash),
            (bash, "echo x >& {a}", math_bash),
            (zsh, "eval : { : {a}", "$(touch CANARY)"),
            (bash, "eval : { : {a}", "$(touch CANARY)"),
        ] {
            let dir = folder();
            let evil = dir.path().join("evil");
            fs::write(&evil, "#!/bin/sh\ntouch CANARY\n").unwrap();
            fs::set_permissions(&evil, fs::Permissions::from_mode(0o755)).unwrap();
            run(
                shell,
                dir.path(),
                &command.replace("{a}", &quote_text(value)),
            );
            assert!(
                files(dir.path()).contains("CANARY"),
                "{} {command}",
                shell.0
            );
            assert!(rule(command).is_err(), "{command}");
        }
    }

    /// Every builtin and reserved word of both shells on this machine, with a
    /// quoted argument that runs a command when it is read as arithmetic or
    /// as code. Where the command ran, the template must be refused.
    #[test]
    fn every_builtin_that_runs_a_quoted_argument_is_refused() {
        const SHAPES: [&str; 14] = [
            "B P",
            "B P x",
            "B x P",
            "B -- P",
            "B -v P x",
            "B -c P",
            "B -A P x",
            "B %d P",
            "B P -eq 0",
            "B P -eq 0 ]]",
            "B -v P ]",
            "B sh -c P",
            "B -v P",
            "B -t P",
        ];
        let listing = [
            "print -rl -- ${(k)builtins} $reswords",
            "compgen -b; compgen -k",
        ];
        let mut ran = BTreeSet::new();
        let mut missed = Vec::new();
        for (shell, list) in SHELLS.into_iter().zip(listing) {
            let dir = folder();
            run(shell, dir.path(), &format!("{{ {list}; }} > names"));
            let names = fs::read_to_string(dir.path().join("names")).unwrap();
            // `suspend` stops a whole process group and `until` loops while
            // its command fails, so neither is run. `suspend` is on the list,
            // and the word after `until` is the name of a command.
            let names: BTreeSet<&str> = names
                .lines()
                .filter(|n| !["suspend", "until"].contains(n))
                .collect();
            assert!(names.len() > 50, "{}", names.len());
            let mut at = 0;
            for name in names {
                for shape in SHAPES {
                    // After such a word `sh` is the program that runs, and a
                    // program that runs its argument is beyond these rules.
                    if shape == "B sh -c P" && BEFORE_A_COMMAND.contains(&name) {
                        continue;
                    }
                    at += 1;
                    // `path` is an array of zsh, `x` will do for bash.
                    let value = format!("path[$(touch C{at})]");
                    let line = shape
                        .split(' ')
                        .map(|w| match w {
                            "B" => name.to_owned(),
                            "P" => quote_text(&value),
                            w => w.to_owned(),
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    run(shell, dir.path(), &line);
                    if dir.path().join(format!("C{at}")).exists() {
                        let template = line.replace(&quote_text(&value), "{a}");
                        if check_template(&template, &[param("a", ParamKind::Text)]).is_ok() {
                            missed.push(format!("{} {template}", shell.0));
                        }
                        ran.insert((shell.0, name.to_owned()));
                    }
                }
            }
        }
        assert!(
            missed.is_empty(),
            "these run a quoted argument: {missed:#?}"
        );
        // The sweep does find them.
        for known in [
            ("/bin/zsh", "printf"),
            ("/bin/zsh", "exit"),
            ("/bin/zsh", "test"),
            ("/bin/bash", "let"),
            ("/bin/bash", "eval"),
        ] {
            assert!(ran.contains(&(known.0, known.1.to_owned())), "{known:?}");
        }
    }

    // ---- What the other parts do with these ---------------------------

    /// One table with the Terminal (`approval.rs`).
    #[test]
    fn the_shared_table_of_lines_that_a_shell_would_change() {
        #[derive(serde::Deserialize)]
        struct Line {
            unit: String,
            times: usize,
            refused: Option<String>,
        }
        let table: Vec<Line> =
            serde_json::from_str(include_str!("../tests/unix-line-cases.json")).unwrap();
        assert!(table.len() > 20);
        for case in table {
            let line = case.unit.repeat(case.times);
            let got = pipe::text::runs_as_shown(&line)
                .err()
                .map(|why| format!("{why:?}"));
            assert_eq!(got, case.refused, "{line:?}");
        }
    }

    #[test]
    fn the_new_refusal_words_are_fixed() {
        for why in [
            ShellChange::TooLong,
            ShellChange::NotAscii,
            ShellChange::Tab,
            ShellChange::Caret,
            ShellChange::History,
        ] {
            assert_eq!(RenderRefusal::Shell(why).words(), why.words());
            assert!(why.words().starts_with("the command "));
        }
        assert_eq!(
            RenderRefusal::TextArgument.words(),
            "a text value starts with a hyphen"
        );
    }

    /// The task recipe of the guide: the two rules of PowerShell for `"` and
    /// a last `\` do not hold here.
    #[test]
    fn a_task_recipe_takes_quotes_and_a_last_backslash() {
        let r = recipe("claude {task} --worktree --permission-mode auto");
        assert_eq!(
            recipes::render(&r, &map(&[("task", r#"say "it's done" \"#)])).unwrap(),
            r#"claude 'say "it'\''s done" \' --worktree --permission-mode auto"#
        );
        assert_eq!(
            recipes::render(&r, &map(&[("task", "--permission-mode plan")])),
            Err(RenderRefusal::TextArgument)
        );
    }

    #[test]
    fn a_folder_must_pass_the_policy_checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allowed");
        let outside = dir.path().join("outside");
        fs::create_dir_all(root.join("repo")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("f.txt"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();
        let policy = crate::policy::Policy {
            allowed_folders: vec![root.clone()],
            ..crate::policy::Policy::default_for(Path::new("/Users/someone"))
        };
        let in_folder = |folder: &str| {
            let mut r = recipe("ls");
            r.folder = folder.to_owned();
            recipes::checked(&[r], &policy)
        };
        assert!(in_folder(&root.join("repo").display().to_string()).is_ok());
        let dotted = format!("{}/../allowed/repo", root.display());
        for bad in [
            outside.display().to_string(),
            root.join("out").display().to_string(),
            root.join("missing").display().to_string(),
            root.join("f.txt").display().to_string(),
            dotted,
            "//host/share".to_owned(),
            "~/repo".to_owned(),
            "relative/path".to_owned(),
            String::new(),
        ] {
            assert_eq!(in_folder(&bad).unwrap_err().field, "folder", "{bad}");
        }
        // A damaged (deny-all) policy refuses every folder.
        let mut r = recipe("ls");
        r.folder = root.join("repo").display().to_string();
        assert!(recipes::checked(&[r], &crate::policy::Policy::deny_all()).is_err());
    }

    /// Random templates of the shells' own words. Every one that the rules
    /// accept is run with values that run a command wherever a shell reads
    /// them as a command, as code or as arithmetic. It found `>&` and the
    /// brace of `eval x {`. No piece can fork without end (no `|`, no `&`,
    /// no loop, and no function is called) or ask for rights.
    #[test]
    fn an_accepted_random_template_never_runs_a_value() {
        const PIECES: [&str; 103] = [
            "{a}",
            "{a}",
            "{a}",
            "{a}",
            "{a}",
            "echo",
            "echo",
            "true",
            ":",
            "eval",
            "eval",
            "exit",
            "printf",
            "test",
            "if { true }",
            "if (true)",
            "if [ -n x ]",
            "if true",
            "then",
            "fi",
            "else",
            "elif",
            "for x (1)",
            "for x in 1",
            "for x",
            "do",
            "done",
            "repeat 1",
            "{",
            "}",
            "{ :",
            ":}",
            "{ : }",
            "always",
            "function g {",
            "function g",
            "case x in",
            "x)",
            "(x)",
            ";;",
            ";&",
            "esac",
            ";",
            ";",
            "&&",
            "||",
            "> f",
            "2>&1",
            ">&",
            "< /dev/null",
            "x=1",
            "x=",
            "x+=1",
            "$(true)",
            "`true`",
            "$(",
            ")",
            "(",
            "\"q\"",
            "'q'",
            "\"",
            "'",
            "\\",
            "$",
            "${x}",
            "$x",
            "$#",
            "command",
            "builtin",
            "noglob",
            "nocorrect",
            "time",
            "coproc",
            "select x in 1",
            "foreach x (1)",
            "end",
            "env",
            "nice",
            "exec",
            "-",
            "-p",
            "--",
            "!",
            "{}",
            "diff <(true)",
            "=(true)",
            "~",
            "^",
            "*",
            "?",
            "#",
            "[",
            "]",
            "git",
            "/bin/test",
            "-v",
            "-eq 0",
            "read",
            "trap",
            "source",
            ".",
            "let",
            "shift",
        ];
        const ACCEPTED: usize = 500;
        let mut seed = 0x1234_5678_9abc_u64;
        let mut roll = move |of: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % of as u64) as usize
        };
        let mut accepted = BTreeSet::new();
        let mut tried = 0;
        while accepted.len() < ACCEPTED {
            tried += 1;
            assert!(tried < 1_000_000, "{}", accepted.len());
            let command: String = (0..2 + roll(7))
                .map(|_| {
                    let gap = if roll(6) == 0 { "" } else { " " };
                    format!("{gap}{}", PIECES[roll(PIECES.len())])
                })
                .collect();
            let text = [param("a", ParamKind::Text)];
            if command.contains("{a}") && check_template(&command, &text).is_ok() {
                accepted.insert(command);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let mut ran = Vec::new();
        let mut at = 0;
        for command in &accepted {
            for (shell, array) in [(SHELLS[0], "path"), (SHELLS[1], "x")] {
                let math = format!("{array}[$(touch ran)]");
                for value in ["./evil", math.as_str()] {
                    at += 1;
                    let cwd = dir.path().join(at.to_string());
                    fs::create_dir(&cwd).unwrap();
                    let evil = cwd.join("evil");
                    fs::write(&evil, "#!/bin/sh\ntouch ran\n").unwrap();
                    fs::set_permissions(&evil, fs::Permissions::from_mode(0o755)).unwrap();
                    run(shell, &cwd, &command.replace("{a}", &quote_text(value)));
                    if cwd.join("ran").exists() {
                        ran.push(format!("{} {command:?} {value}", shell.0));
                    }
                }
            }
        }
        assert!(ran.is_empty(), "a value ran: {ran:#?}");
    }
}
