//! What a command may look like to the person who approves it. Both programs
//! refuse a command with a character from this list, so that the text in the
//! approval bar is the text that runs.

/// A character that shows as nothing, or that changes the order in which
/// other characters show. `char::is_control` does not cover these.
pub fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{00AD}'
        | '\u{034F}'
        | '\u{061C}'
        | '\u{115F}'
        | '\u{1160}'
        | '\u{17B4}'
        | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3164}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF9}'..='\u{FFFB}'
        | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E007F}')
}

pub fn has_hidden(s: &str) -> bool {
    s.chars().any(is_hidden)
}

/// The most bytes of a command on a Unix pty. Until a shell reads key by key
/// (while its start files run, and for a timed run), the terminal holds one
/// line of 1024 bytes: of a longer one it drops the end and the carriage
/// return, and the next Enter would run what is left.
#[cfg(unix)]
pub const MAX_UNIX_LINE_BYTES: usize = 1023;

/// Why zsh or bash in a tab would not run a line as a person reads it.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellChange {
    TooLong,
    NotAscii,
    Tab,
    Caret,
    History,
}

#[cfg(unix)]
impl ShellChange {
    /// Fixed words. The sender of a refused command reads them.
    pub fn words(self) -> &'static str {
        match self {
            Self::TooLong => "the command is over 1023 bytes and the terminal would cut it",
            Self::NotAscii => {
                "the command has a character outside ASCII, which a key binding of the shell could change"
            }
            Self::Tab => "the command has a tab that the shell would use to complete a name",
            Self::Caret => {
                "the command starts with a `^` that zsh and bash read as a change to the last command"
            }
            Self::History => "the command has a `!` that zsh or bash would replace from history",
        }
    }
}

/// Refuses a line that zsh or bash in a tab would not run as it reads. The
/// line is written as typed text, so the shell acts on it as it does on
/// typing: a tab completes a name into the line, a `!` or a leading `^` puts
/// text of the person's history into it (in single quotes too, as this reads
/// no quoting), and a long line is cut. PowerShell has none of these but the
/// tab, which the Agent refuses for both. The Agent asks before it proposes
/// and the Terminal asks before it shows the bar.
///
/// Only ASCII is typed. A byte above 127 can be a key of the person's (zsh
/// with `bindkey -m`, bash with `convert-meta` or in a `C` locale): it moves
/// the cursor, so that the rest of a quoted value lands outside its quotes
/// and runs.
#[cfg(unix)]
pub fn runs_as_shown(command: &str) -> Result<(), ShellChange> {
    if command.len() > MAX_UNIX_LINE_BYTES {
        return Err(ShellChange::TooLong);
    }
    if !command.is_ascii() {
        return Err(ShellChange::NotAscii);
    }
    if command.contains('\t') {
        return Err(ShellChange::Tab);
    }
    if command.trim_start().starts_with('^') {
        return Err(ShellChange::Caret);
    }
    // A `!` is plain text to both shells before a space, `=`, `(` or the end
    // of the line.
    let plain = command.match_indices('!').all(|(at, _)| {
        matches!(
            command[at + 1..].chars().next(),
            None | Some(' ' | '=' | '(')
        )
    });
    if plain {
        Ok(())
    } else {
        Err(ShellChange::History)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_and_invisible_characters_are_hidden() {
        for c in [
            '\u{00AD}',
            '\u{061C}',
            '\u{200B}',
            '\u{200D}',
            '\u{200E}',
            '\u{200F}',
            '\u{2028}',
            '\u{202A}',
            '\u{202D}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{3164}',
            '\u{FEFF}',
            '\u{E0001}',
            '\u{E007F}',
        ] {
            assert!(has_hidden(&format!("git status {c} x")), "{:04X}", c as u32);
        }
    }

    #[test]
    fn ordinary_text_is_not_hidden() {
        for s in [
            "git commit -m \"it's done\"",
            "echo \u{e9}\u{f1}\u{2019}\u{2014}",
            "echo \u{65e5}\u{672c}\u{8a9e}",
            "echo \u{5d0}\u{5d1}",
            "echo \u{1F600}",
            "a\tb",
        ] {
            assert!(!has_hidden(s), "{s}");
        }
    }
}
