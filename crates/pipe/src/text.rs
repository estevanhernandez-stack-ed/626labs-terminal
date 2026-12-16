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
