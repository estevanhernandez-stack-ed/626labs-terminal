//! The stream filter of broadcast mode: the mask over a tab's output as it
//! comes, a chunk at a time.
//!
//! A tab's output is text with escape sequences between. The filter passes
//! every escape sequence on untouched and masks only the text, with four
//! exceptions: a terminal title (OSC 0, 1 and 2) and the address of a link
//! (OSC 8) are masked inside the sequence, the start and end marks of a
//! recipe's result (`6262;...`, see `shell_report.rs`) pass as they are,
//! and a picture is dropped whole.
//!
//! A picture is pixels, and no mask can judge pixels. So nothing of one
//! reaches the window while the mode is on: a Sixel (a device control
//! string whose head ends in `q`), the inline picture of iTerm2 (OSC 1337,
//! and with it every other use of that number), and a Kitty picture (an
//! APC that starts with `G`; the window draws none today, and the guard is
//! here for the day it does). The text after a picture stands where the
//! picture would have started.
//!
//! A path or a token can come in two chunks. So the filter keeps a run of
//! text: what it already showed of the run (the context, at most
//! [`CONTEXT_CAP`] bytes) and what it holds back. A run goes on across a
//! colour change (SGR), and ends at a line end, any other control
//! character, and any other escape sequence (a cursor move, for one).
//!
//! The held part is the tail that could still become a match: the last word,
//! a match that reaches the end, the start of an alias. It is shown when the
//! next chunk settles it, at the end of the run, when it grows past
//! [`HOLD_CAP`] bytes, or when the tab is quiet for [`QUIET`]
//! ([`Filter::flush`], called by the reader), so a prompt never waits
//! hidden. Text that comes after a part was shown is still masked with the
//! context, so a path typed one key at a time is masked from the point
//! where it reads as a path.
//!
//! Known limit: a program that draws a word in pieces with cursor moves
//! between (a full-screen app repainting) ends the run at each move, so a
//! word drawn that way can show. The broadcast run measures this (item 7).

use super::mask::{self, Aliases, Kind};
use std::time::Duration;

/// The longest tail the filter holds back, in bytes. Past it the held text
/// is shown masked, and when it ended inside a masked part, the rest of
/// that word shows as dots too.
pub const HOLD_CAP: usize = 256;

/// How long a tab must be quiet before the held tail is shown.
pub const QUIET: Duration = Duration::from_millis(50);

/// How much of the run's shown text the filter keeps to judge what comes
/// next, in bytes.
pub const CONTEXT_CAP: usize = 256;

/// The longest title or link address the filter keeps, in bytes. The rest
/// of a longer one is dropped; the window cuts a title far shorter anyway.
const STRING_CAP: usize = 4096;

/// The longest control sequence (CSI) the filter collects. A longer one is
/// not a real sequence: it goes on as it is.
const CSI_CAP: usize = 256;

/// The longest head of an OSC (its number) and of a device control string
/// (what stands before its final byte) the filter collects. A longer one is
/// not a real sequence, and the window could still read a picture from it:
/// nothing of it goes on.
const HEAD_CAP: usize = 64;

/// The OSC number of iTerm2's own sequences. One of them is a picture.
const PICTURE_OSC: &str = "1337";

const ESC: char = '\u{1b}';
const BEL: char = '\u{7}';
/// The 8-bit forms of the introducers and of the string end.
const C1_DCS: char = '\u{90}';
const C1_SOS: char = '\u{98}';
const C1_CSI: char = '\u{9b}';
const C1_ST: char = '\u{9c}';
const C1_OSC: char = '\u{9d}';
const C1_PM: char = '\u{9e}';
const C1_APC: char = '\u{9f}';

/// A part of the held run: text, or a sequence that does not move the cursor.
#[derive(Debug)]
enum Seg {
    Text(String),
    Esc(String),
}

#[derive(Debug)]
enum State {
    Ground,
    /// After ESC: the sequence so far.
    Esc(String),
    /// A control sequence (CSI): the sequence so far.
    Csi(String),
    /// An OSC before its number is known: the sequence so far.
    OscHead(String),
    /// An OSC whose text is masked (a title, a link address).
    OscMasked {
        head: String,
        body: String,
        esc: bool,
    },
    /// A device control string (DCS) before its final byte: the sequence
    /// so far.
    DcsHead(String),
    /// An APC before its first character: the sequence so far.
    ApcHead(String),
    /// A string that goes on untouched (another OSC, DCS, SOS, PM, APC),
    /// sent as it comes. `bel` says BEL ends it (OSC only).
    Pass {
        esc: bool,
        bel: bool,
    },
    /// A picture: nothing of the string goes on. `bel` says BEL ends it
    /// (OSC only).
    Drop {
        esc: bool,
        bel: bool,
    },
}

/// The filter of one tab.
#[derive(Debug)]
pub struct Filter {
    state: State,
    /// The text of the run already shown, for context.
    shown: String,
    /// The held part of the run.
    held: Vec<Seg>,
    /// The held text was cut inside a masked part: the rest of that word is
    /// dots.
    carry: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

fn is_title_or_link(number: &str) -> bool {
    matches!(number, "0" | "1" | "2" | "8")
}

/// The number of an OSC as the window reads it, from the sequence so far:
/// without leading zeros, so `02` is a title and `01337` is a picture here
/// as they are there.
fn osc_number(seq: &str) -> &str {
    let digits = seq
        .trim_start_matches(ESC)
        .trim_start_matches(']')
        .trim_start_matches(C1_OSC)
        .trim_end_matches(';');
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() && !digits.is_empty() {
        "0"
    } else {
        significant
    }
}

/// Whether a device control string with this head and final byte is a
/// picture, or could be read as one. The window draws a Sixel from a string
/// whose final byte is `q`. Two known strings end in `q` and draw nothing:
/// the request for a setting (`$q`) and for a capability (`+q`). Those two
/// pass. Every other `q` is dropped, whatever stands before it.
fn is_picture_dcs(head: &str, last: char) -> bool {
    if last != 'q' {
        return false;
    }
    let inner: String = head
        .trim_start_matches(ESC)
        .trim_start_matches('P')
        .trim_start_matches(C1_DCS)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    !matches!(inner.as_str(), "$" | "+")
}

/// The start or end mark of a recipe's result, as the PowerShell form sends
/// it in a title (`shell_report.ps1`): no secret, and the page needs it as
/// it is.
fn is_result_mark(body: &str) -> bool {
    let parts: Vec<&str> = body.split(';').collect();
    let digits = |s: &str, max: usize| {
        let s = s.strip_prefix('-').unwrap_or(s);
        !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())
    };
    let nonce = |s: &str| {
        s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    match parts.as_slice() {
        ["6262", "C", n, row, col] => nonce(n) && digits(row, 5) && digits(col, 5),
        ["6262", "D", n, code, row, col] => {
            nonce(n) && digits(code, 10) && digits(row, 5) && digits(col, 5)
        }
        _ => false,
    }
}

/// The masked text of a title or link sequence (`body` is after the
/// number's `;`).
fn mask_string(number: &str, body: &str, aliases: &Aliases) -> String {
    if number != "8" && is_result_mark(body) {
        return body.to_owned();
    }
    mask::mask_text(body, aliases)
}

/// Where a match of an alias could start at the end of `text`: the byte
/// offset of the earliest start of a name that `text` ends with a part of.
fn alias_start(text: &str, aliases: &Aliases) -> Option<usize> {
    let mut best: Option<usize> = None;
    for name in aliases.names() {
        let name: Vec<char> = name.chars().collect();
        let tail: Vec<(usize, char)> = text.char_indices().rev().take(name.len()).collect();
        // tail is newest first.
        for k in (1..name.len().min(tail.len() + 1)).rev() {
            let same = (0..k).all(|i| {
                let (_, c) = tail[k - 1 - i];
                c.to_lowercase().eq(name[i].to_lowercase())
            });
            if !same {
                continue;
            }
            let at = tail[k - 1].0;
            let before = text[..at].chars().next_back();
            let word = |c: char| c.is_alphanumeric() || c == '_';
            if before.is_some_and(word) && word(name[0]) {
                continue;
            }
            best = Some(best.map_or(at, |b: usize| b.min(at)));
            break;
        }
    }
    best
}

impl Filter {
    pub fn new() -> Self {
        Self {
            state: State::Ground,
            shown: String::new(),
            held: Vec::new(),
            carry: false,
        }
    }

    /// Whether text waits to be shown. The reader calls [`Filter::flush`]
    /// after [`QUIET`] when it does.
    pub fn holds(&self) -> bool {
        self.held
            .iter()
            .any(|s| matches!(s, Seg::Text(t) if !t.is_empty()))
    }

    /// What to send to the window for `chunk`.
    pub fn push(&mut self, chunk: &str, aliases: &Aliases) -> String {
        let mut out = String::with_capacity(chunk.len() + 16);
        for c in chunk.chars() {
            self.step(c, &mut out, aliases);
        }
        self.settle(&mut out, aliases);
        out
    }

    /// The tab was quiet: show the held text, masked as far as it can be
    /// judged now. The run's context stays.
    pub fn flush(&mut self, aliases: &Aliases) -> String {
        let mut out = String::new();
        let len = self.held_text().len();
        self.emit(len, &mut out, aliases);
        out
    }

    fn held_text(&self) -> String {
        self.held
            .iter()
            .filter_map(|s| match s {
                Seg::Text(t) => Some(t.as_str()),
                Seg::Esc(_) => None,
            })
            .collect()
    }

    fn held_bytes(&self) -> usize {
        self.held
            .iter()
            .map(|s| match s {
                Seg::Text(t) | Seg::Esc(t) => t.len(),
            })
            .sum()
    }

    fn push_text(&mut self, c: char) {
        if let Some(Seg::Text(t)) = self.held.last_mut() {
            t.push(c);
        } else {
            self.held.push(Seg::Text(c.to_string()));
        }
    }

    /// The run ends: everything held is shown. With `clear` the context goes
    /// too (a line end, a cursor move).
    fn end_run(&mut self, clear: bool, out: &mut String, aliases: &Aliases) {
        let len = self.held_text().len();
        self.emit(len, out, aliases);
        if clear {
            self.shown.clear();
            self.carry = false;
        }
    }

    fn step(&mut self, c: char, out: &mut String, aliases: &Aliases) {
        let state = std::mem::replace(&mut self.state, State::Ground);
        self.state = match state {
            State::Ground => self.ground(c, out, aliases),
            State::Esc(mut seq) => {
                match c {
                    '[' => {
                        seq.push(c);
                        State::Csi(seq)
                    }
                    ']' => {
                        seq.push(c);
                        State::OscHead(seq)
                    }
                    'P' => {
                        self.end_run(true, out, aliases);
                        seq.push(c);
                        State::DcsHead(seq)
                    }
                    '_' => {
                        self.end_run(true, out, aliases);
                        seq.push(c);
                        State::ApcHead(seq)
                    }
                    'X' | '^' => {
                        self.end_run(true, out, aliases);
                        out.push_str(&seq);
                        out.push(c);
                        State::Pass {
                            esc: false,
                            bel: false,
                        }
                    }
                    ESC => State::Esc(c.to_string()),
                    '\u{20}'..='\u{2f}' => {
                        seq.push(c);
                        State::Esc(seq)
                    }
                    '\u{30}'..='\u{7e}' => {
                        // ESC 7, ESC 8, a character set: may move the
                        // cursor, so the run ends.
                        self.end_run(true, out, aliases);
                        out.push_str(&seq);
                        out.push(c);
                        State::Ground
                    }
                    _ => {
                        // Not a sequence after all: send what came, and read
                        // the character again.
                        self.end_run(true, out, aliases);
                        out.push_str(&seq);
                        self.ground(c, out, aliases)
                    }
                }
            }
            State::Csi(mut seq) => match c {
                '\u{20}'..='\u{3f}' if seq.len() < CSI_CAP => {
                    seq.push(c);
                    State::Csi(seq)
                }
                '\u{40}'..='\u{7e}' => {
                    seq.push(c);
                    if c == 'm' {
                        // A colour change: the run goes on.
                        self.held.push(Seg::Esc(seq));
                    } else {
                        self.end_run(true, out, aliases);
                        out.push_str(&seq);
                    }
                    State::Ground
                }
                _ => {
                    self.end_run(true, out, aliases);
                    out.push_str(&seq);
                    self.ground(c, out, aliases)
                }
            },
            State::OscHead(mut seq) => {
                let number = osc_number(&seq).to_owned();
                match c {
                    '0'..='9' if number.len() < 8 && seq.len() < HEAD_CAP => {
                        seq.push(c);
                        State::OscHead(seq)
                    }
                    '0'..='9' => {
                        // No real number is this long.
                        self.end_run(false, out, aliases);
                        State::Drop {
                            esc: false,
                            bel: true,
                        }
                    }
                    ';' if is_title_or_link(&number) => {
                        seq.push(c);
                        State::OscMasked {
                            head: seq,
                            body: String::new(),
                            esc: false,
                        }
                    }
                    ';' if number == PICTURE_OSC => {
                        // The inline picture of iTerm2.
                        self.end_run(false, out, aliases);
                        State::Drop {
                            esc: false,
                            bel: true,
                        }
                    }
                    BEL | C1_ST => {
                        // A short OSC with no text: it draws nothing.
                        seq.push(c);
                        self.held.push(Seg::Esc(seq));
                        State::Ground
                    }
                    ESC => {
                        // Its end may be ESC \: a passing string that holds
                        // the ESC.
                        self.end_run(false, out, aliases);
                        out.push_str(&seq);
                        State::Pass {
                            esc: true,
                            bel: true,
                        }
                    }
                    _ => {
                        self.end_run(false, out, aliases);
                        out.push_str(&seq);
                        out.push(c);
                        State::Pass {
                            esc: false,
                            bel: true,
                        }
                    }
                }
            }
            State::OscMasked {
                head,
                mut body,
                esc,
            } => {
                let end = |filter: &mut Self, body: &str, tail: &str| {
                    let masked = mask_string(osc_number(&head), body, aliases);
                    filter.held.push(Seg::Esc(format!("{head}{masked}{tail}")));
                };
                if esc {
                    if c == '\\' {
                        end(self, &body, "\u{1b}\\");
                        State::Ground
                    } else {
                        // The string was cut by another sequence: it ends
                        // here, and the ESC starts the next one.
                        end(self, &body, "\u{1b}\\");
                        self.step_from_esc(c, out, aliases)
                    }
                } else {
                    match c {
                        BEL => {
                            end(self, &body, "\u{7}");
                            State::Ground
                        }
                        C1_ST => {
                            end(self, &body, "\u{9c}");
                            State::Ground
                        }
                        ESC => State::OscMasked {
                            head,
                            body,
                            esc: true,
                        },
                        '\u{18}' | '\u{1a}' => {
                            // CAN and SUB end a string with no effect.
                            State::Ground
                        }
                        _ => {
                            if body.len() < STRING_CAP {
                                body.push(c);
                            }
                            State::OscMasked {
                                head,
                                body,
                                esc: false,
                            }
                        }
                    }
                }
            }
            State::DcsHead(mut seq) => match c {
                ESC => {
                    // The string ends here, or another sequence cuts it.
                    out.push_str(&seq);
                    State::Pass {
                        esc: true,
                        bel: false,
                    }
                }
                C1_ST | '\u{18}' | '\u{1a}' => {
                    out.push_str(&seq);
                    out.push(c);
                    State::Ground
                }
                '\u{40}'..='\u{7e}' => {
                    if is_picture_dcs(&seq, c) {
                        State::Drop {
                            esc: false,
                            bel: false,
                        }
                    } else {
                        out.push_str(&seq);
                        out.push(c);
                        State::Pass {
                            esc: false,
                            bel: false,
                        }
                    }
                }
                _ if seq.len() < HEAD_CAP => {
                    seq.push(c);
                    State::DcsHead(seq)
                }
                // No real head is this long.
                _ => State::Drop {
                    esc: false,
                    bel: false,
                },
            },
            State::ApcHead(seq) => match c {
                // A Kitty picture.
                'G' => State::Drop {
                    esc: false,
                    bel: false,
                },
                ESC => {
                    out.push_str(&seq);
                    State::Pass {
                        esc: true,
                        bel: false,
                    }
                }
                C1_ST | '\u{18}' | '\u{1a}' => {
                    out.push_str(&seq);
                    out.push(c);
                    State::Ground
                }
                _ => {
                    out.push_str(&seq);
                    out.push(c);
                    State::Pass {
                        esc: false,
                        bel: false,
                    }
                }
            },
            State::Drop { esc, bel } => {
                if esc {
                    if c == '\\' {
                        State::Ground
                    } else {
                        // The string was cut by another sequence: the held
                        // ESC starts it.
                        self.step_from_esc(c, out, aliases)
                    }
                } else {
                    match c {
                        ESC => State::Drop { esc: true, bel },
                        C1_ST | '\u{18}' | '\u{1a}' => State::Ground,
                        BEL if bel => State::Ground,
                        _ => State::Drop { esc: false, bel },
                    }
                }
            }
            State::Pass { esc, bel } => {
                if esc {
                    if c == '\\' {
                        out.push(ESC);
                        out.push(c);
                        State::Ground
                    } else {
                        // The string was cut by another sequence: the held
                        // ESC starts it.
                        self.step_from_esc(c, out, aliases)
                    }
                } else {
                    match c {
                        // Held until the next character says what it is.
                        ESC => State::Pass { esc: true, bel },
                        C1_ST | '\u{18}' | '\u{1a}' => {
                            out.push(c);
                            State::Ground
                        }
                        BEL if bel => {
                            out.push(c);
                            State::Ground
                        }
                        _ => {
                            out.push(c);
                            State::Pass { esc: false, bel }
                        }
                    }
                }
            }
        };
    }

    /// `c` comes right after an ESC that is still held in no sequence: as
    /// if the ESC were read again.
    fn step_from_esc(&mut self, c: char, out: &mut String, aliases: &Aliases) -> State {
        self.state = State::Esc(ESC.to_string());
        self.step(c, out, aliases);
        std::mem::replace(&mut self.state, State::Ground)
    }

    fn ground(&mut self, c: char, out: &mut String, aliases: &Aliases) -> State {
        match c {
            ESC => State::Esc(c.to_string()),
            C1_CSI => State::Csi(c.to_string()),
            C1_OSC => State::OscHead(c.to_string()),
            C1_DCS => {
                self.end_run(true, out, aliases);
                State::DcsHead(c.to_string())
            }
            C1_APC => {
                self.end_run(true, out, aliases);
                State::ApcHead(c.to_string())
            }
            C1_SOS | C1_PM => {
                self.end_run(true, out, aliases);
                out.push(c);
                State::Pass {
                    esc: false,
                    bel: false,
                }
            }
            '\t' => {
                self.push_text(c);
                State::Ground
            }
            c if c.is_control() => {
                self.end_run(true, out, aliases);
                out.push(c);
                State::Ground
            }
            c => {
                self.push_text(c);
                State::Ground
            }
        }
    }

    /// At the end of a chunk: show what is settled, hold the rest.
    fn settle(&mut self, out: &mut String, aliases: &Aliases) {
        let held = self.held_text();
        if self.held_bytes() > HOLD_CAP {
            let masked = self.emit(held.len(), out, aliases);
            if masked {
                self.carry = true;
            }
            return;
        }
        if held.is_empty() {
            self.emit(0, out, aliases);
            return;
        }
        let text = format!("{}{}", self.shown, held);
        let base = self.shown.len();
        // The last word.
        let mut tail = held
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        // A match that reaches the end can still grow.
        for s in mask::spans(&text, aliases) {
            if s.end == text.len() {
                tail = tail.min(s.start.saturating_sub(base));
            }
        }
        // The start of an alias.
        if let Some(at) = alias_start(&text, aliases) {
            tail = tail.min(at.saturating_sub(base));
        }
        self.emit(tail, out, aliases);
    }

    /// Shows the first `upto` bytes of the held text, masked with the
    /// context, and every sequence before them (all of them when `upto` is
    /// the whole text). Returns whether the last character shown was masked.
    fn emit(&mut self, upto: usize, out: &mut String, aliases: &Aliases) -> bool {
        let held = self.held_text();
        let base = self.shown.len();
        let text = format!("{}{}", self.shown, held);
        let spans = mask::spans(&text, aliases);
        let mut upto = upto.min(held.len());
        let all = upto == held.len();
        // Never cut through a part that starts in the held text: it shows
        // whole or not yet.
        if !all {
            for s in &spans {
                if s.start >= base && s.start < base + upto && base + upto < s.end {
                    upto = s.start - base;
                }
            }
        }
        while !held.is_char_boundary(upto) {
            upto -= 1;
        }
        let carry_end = if self.carry {
            held.find(char::is_whitespace).unwrap_or(held.len())
        } else {
            0
        };
        let mut off = 0;
        let mut si = 0;
        let mut last_masked = false;
        let mut rest = Vec::new();
        for seg in std::mem::take(&mut self.held) {
            match seg {
                Seg::Esc(e) => {
                    if off < upto || all {
                        out.push_str(&e);
                    } else {
                        rest.push(Seg::Esc(e));
                    }
                }
                Seg::Text(t) => {
                    if off >= upto {
                        off += t.len();
                        rest.push(Seg::Text(t));
                        continue;
                    }
                    let take = t.len().min(upto - off);
                    for (i, ch) in t[..take].char_indices() {
                        let p = base + off + i;
                        while si < spans.len() && spans[si].end <= p {
                            si += 1;
                        }
                        let span = spans.get(si).filter(|s| s.start <= p);
                        match span {
                            Some(s) => {
                                match s.kind {
                                    Kind::Alias(_) if s.start >= base => {
                                        if p == s.start {
                                            out.push_str(&mask::replacement(&text, s, aliases));
                                        }
                                    }
                                    _ => out.push_str(&mask::dots(mask::char_width(ch))),
                                }
                                last_masked = true;
                            }
                            None if off + i < carry_end => {
                                out.push_str(&mask::dots(mask::char_width(ch)));
                                last_masked = true;
                            }
                            None => {
                                out.push(ch);
                                last_masked = false;
                            }
                        }
                    }
                    if take < t.len() {
                        rest.push(Seg::Text(t[take..].to_owned()));
                    }
                    off += t.len();
                }
            }
        }
        self.held = rest;
        if self.carry && held[..upto].contains(char::is_whitespace) {
            self.carry = false;
        }
        self.shown.push_str(&held[..upto]);
        if self.shown.len() > CONTEXT_CAP {
            let mut cut = self.shown.len() - CONTEXT_CAP;
            while !self.shown.is_char_boundary(cut) {
                cut += 1;
            }
            self.shown.drain(..cut);
        }
        last_masked && upto > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::mask::{dots, Alias};

    fn none() -> Aliases {
        Aliases::none()
    }

    fn host() -> Aliases {
        Aliases::new(vec![Alias {
            name: "Example".to_owned(),
            show: Some("Host".to_owned()),
        }])
    }

    /// What the window gets for `chunks`, with a quiet flush at the end.
    fn run(chunks: &[&str], aliases: &Aliases) -> String {
        let mut f = Filter::new();
        let mut out: String = chunks.iter().map(|c| f.push(c, aliases)).collect();
        out.push_str(&f.flush(aliases));
        out
    }

    // A fake token, built at run time so the secret scan finds nothing.
    fn token() -> String {
        ["gh", "p_", &"aB3".repeat(12)].concat()
    }

    #[test]
    fn plain_text_and_escapes_pass_untouched() {
        let text = "\u{1b}[31mred\u{1b}[0m and \u{1b}[2J\u{1b}[H home\r\n";
        assert_eq!(run(&[text], &none()), text);
        // Every split of the text gives the same.
        for at in 1..text.len() {
            if text.is_char_boundary(at) {
                assert_eq!(
                    run(&[&text[..at], &text[at..]], &none()),
                    text,
                    "split {at}"
                );
            }
        }
    }

    #[test]
    fn a_token_split_across_two_chunks() {
        let t = token();
        let (a, b) = t.split_at(10);
        let mut f = Filter::new();
        let first = f.push(&format!("key {a}"), &none());
        assert_eq!(first, "key ", "the start of the token is held");
        assert!(f.holds());
        let second = f.push(&format!("{b} done\r\n"), &none());
        assert_eq!(second, format!("{} done\r\n", dots(t.len())));
        // An alias split the same way.
        assert_eq!(
            run(&["hello Exa", "mple there\r\n"], &host()),
            "hello Host    there\r\n"
        );
    }

    #[test]
    fn a_path_split_mid_escape() {
        let out = run(&["PS C:\\Users\\exa\u{1b}[1", "mmple\u{1b}[0m> "], &none());
        assert_eq!(
            out,
            format!("PS {}\u{1b}[1m{}\u{1b}[0m> ", dots(12), dots(4))
        );
    }

    #[test]
    fn an_escape_split_across_chunks() {
        assert_eq!(
            run(&["\u{1b}[3", "1mred\u{1b}[0m\r\n"], &none()),
            "\u{1b}[31mred\u{1b}[0m\r\n"
        );
        // A progress report and a control string that is no picture pass
        // whole: nothing inside them is masked.
        assert_eq!(
            run(&["\u{1b}]9;4;1;5", "0\u{7}"], &none()),
            "\u{1b}]9;4;1;50\u{7}"
        );
        let request = "\u{1b}P+q544e3b12345678\u{1b}\\";
        assert_eq!(run(&[&request[..9], &request[9..]], &none()), request);
    }

    #[test]
    fn the_quiet_flush_shows_a_held_prompt() {
        let mut f = Filter::new();
        assert_eq!(f.push("user$", &none()), "");
        assert!(f.holds());
        assert_eq!(f.flush(&none()), "user$");
        assert!(!f.holds());
        // Held text that is a match is masked when flushed.
        assert_eq!(f.push(" someone@example.com", &none()), " ");
        assert_eq!(f.flush(&none()), dots(19));
    }

    #[test]
    fn typed_one_key_at_a_time_is_masked_from_where_it_reads_as_a_path() {
        let mut f = Filter::new();
        let mut out = String::new();
        for c in "C:\\Users\\example".chars() {
            out.push_str(&f.push(&c.to_string(), &none()));
            out.push_str(&f.flush(&none()));
        }
        assert_eq!(out, format!("C:{}", dots(14)));
    }

    #[test]
    fn a_title_with_an_account_name_is_masked() {
        assert_eq!(
            run(&["\u{1b}]0;Example at work\u{7}"], &host()),
            "\u{1b}]0;Host    at work\u{7}"
        );
        assert_eq!(
            run(&["\u{1b}]2;C:\\Users\\x", "\u{1b}\\"], &none()),
            format!("\u{1b}]2;{}\u{1b}\\", dots(10))
        );
        // The 8-bit form too.
        assert_eq!(
            run(&["\u{9d}0;Example\u{9c}"], &host()),
            "\u{9d}0;Host   \u{9c}"
        );
        // A link's address.
        assert_eq!(
            run(
                &["\u{1b}]8;;https://example.com\u{1b}\\x\u{1b}]8;;\u{1b}\\"],
                &none()
            ),
            format!("\u{1b}]8;;{}\u{1b}\\x\u{1b}]8;;\u{1b}\\", dots(19))
        );
        // A result mark passes as it is.
        let mark = format!(
            "\u{1b}]0;6262;D;{};0;3;4\u{7}",
            "0123456789abcdef".repeat(2)
        );
        assert_eq!(run(&[&mark], &none()), mark);
    }

    #[test]
    fn a_cursor_move_ends_the_run() {
        // The context goes with the move, so text after it is judged alone.
        assert_eq!(
            run(&["ab", "\u{1b}[5Gcd\r\n"], &none()),
            "ab\u{1b}[5Gcd\r\n"
        );
    }

    #[test]
    fn a_long_run_is_shown_at_the_cap_and_the_rest_of_a_masked_word_is_dots() {
        let long = format!("C:\\{}", "a".repeat(HOLD_CAP + 10));
        let mut f = Filter::new();
        let first = f.push(&long, &none());
        assert_eq!(first, dots(long.len()));
        let second = f.push("tail more\r\n", &none());
        assert_eq!(second, format!("{} more\r\n", dots(4)));
        // A long plain word is not masked.
        let word = "-".repeat(HOLD_CAP + 10);
        assert_eq!(run(&[&word, "\r\n"], &none()), format!("{word}\r\n"));
    }

    #[test]
    fn width_is_kept_in_the_stream() {
        let text = "日本 C:\\Users\\日本\\x\r\n";
        let out = run(&[text], &none());
        assert_eq!(mask::width(&out), mask::width(text));
        assert!(out.starts_with("日本 "));
    }

    /// Every split of `text` in two chunks gives `want`.
    fn every_split(text: &str, want: &str) {
        assert_eq!(run(&[text], &none()), want, "whole");
        for at in 1..text.len() {
            if text.is_char_boundary(at) {
                assert_eq!(
                    run(&[&text[..at], &text[at..]], &none()),
                    want,
                    "split {at}"
                );
            }
        }
    }

    // A small Sixel: a raster line, a colour, two rows of dots.
    const SIXEL_BODY: &str = "\"1;1;6;12#0;2;100;0;0#0~~~~~~-~~~~~~";

    #[test]
    fn a_sixel_picture_is_dropped_whole() {
        for start in ["\u{1b}Pq", "\u{1b}P0;0;0q", "\u{1b}P9;1q", "\u{90}q"] {
            for end in ["\u{1b}\\", "\u{9c}"] {
                let text = format!("before {start}{SIXEL_BODY}{end}after\r\n");
                every_split(&text, "before after\r\n");
            }
        }
        // Cut short by CAN, and by another sequence, which is kept.
        every_split(&format!("a\u{1b}Pq{SIXEL_BODY}\u{18}b\r\n"), "ab\r\n");
        every_split(
            &format!("a\u{1b}Pq{SIXEL_BODY}\u{1b}[1mb\r\n"),
            "a\u{1b}[1mb\r\n",
        );
    }

    #[test]
    fn a_string_that_could_be_read_as_a_sixel_is_dropped_too() {
        // Control characters in the head, which a terminal skips.
        every_split(
            &format!("a\u{1b}P\n0;\u{7f}1q{SIXEL_BODY}\u{1b}\\b\r\n"),
            "ab\r\n",
        );
        // A private mark or an unknown intermediate before the q.
        every_split(&format!("a\u{1b}P?q{SIXEL_BODY}\u{9c}b\r\n"), "ab\r\n");
        every_split(&format!("a\u{1b}P!q{SIXEL_BODY}\u{9c}b\r\n"), "ab\r\n");
        // A head past the cap.
        let long = format!("a\u{1b}P{}q{SIXEL_BODY}\u{9c}b\r\n", "1;".repeat(HEAD_CAP));
        every_split(&long, "ab\r\n");
    }

    #[test]
    fn a_control_string_that_is_no_picture_passes() {
        for text in [
            // The request for a setting, and for a capability.
            "a\u{1b}P$qm\u{1b}\\b\r\n",
            "a\u{1b}P+q544e\u{1b}\\b\r\n",
            "a\u{90}$qm\u{9c}b\r\n",
            // Another final byte.
            "a\u{1b}P1$r0m\u{1b}\\b\r\n",
            "a\u{1b}P=1s\u{1b}\\b\r\n",
            // An empty one, and one cut by another sequence.
            "a\u{1b}P\u{1b}\\b\r\n",
            "a\u{1b}P0;1\u{1b}[1mb\r\n",
            // The other strings.
            "a\u{1b}Xnote\u{1b}\\b\r\n",
            "a\u{1b}^note\u{1b}\\b\r\n",
            "a\u{1b}_note\u{1b}\\b\r\n",
            "a\u{9f}note\u{9c}b\r\n",
            "a\u{1b}_\u{1b}\\b\r\n",
        ] {
            every_split(text, text);
        }
    }

    #[test]
    fn an_iterm2_picture_is_dropped_whole() {
        let body = "File=inline=1;size=4:AAAA";
        for (start, end) in [
            ("\u{1b}]1337;", "\u{7}"),
            ("\u{1b}]1337;", "\u{1b}\\"),
            ("\u{9d}1337;", "\u{9c}"),
            // The window reads a number without its leading zeros.
            ("\u{1b}]01337;", "\u{7}"),
            ("\u{1b}]000000001337;", "\u{7}"),
        ] {
            let text = format!("before {start}{body}{end}after\r\n");
            every_split(&text, "before after\r\n");
        }
        // Every other use of the number goes too: one of them names a folder.
        every_split(
            "a\u{1b}]1337;CurrentDir=C:\\Users\\example\u{7}b\r\n",
            "ab\r\n",
        );
        // A number too long to be real, which could still end in 1337.
        let zeros = format!("a\u{1b}]{}1337;File=:AAAA\u{7}b\r\n", "0".repeat(HEAD_CAP));
        every_split(&zeros, "ab\r\n");
        // Another number passes as it is.
        let other = "a\u{1b}]133;A\u{7}b\u{1b}]7;x\u{1b}\\c\r\n";
        every_split(other, other);
    }

    #[test]
    fn a_kitty_picture_is_dropped_whole() {
        every_split("a\u{1b}_Gf=100,a=T;AAAA\u{1b}\\b\r\n", "ab\r\n");
        every_split("a\u{9f}Ga=d\u{9c}b\r\n", "ab\r\n");
    }

    #[test]
    fn a_title_or_link_number_with_leading_zeros_is_masked_too() {
        assert_eq!(
            run(&["\u{1b}]02;C:\\Users\\x\u{7}"], &none()),
            format!("\u{1b}]02;{}\u{7}", dots(10))
        );
        assert_eq!(
            run(&["\u{1b}]008;;https://example.com\u{1b}\\"], &none()),
            format!("\u{1b}]008;;{}\u{1b}\\", dots(19))
        );
        assert_eq!(osc_number("\u{1b}]"), "");
        assert_eq!(osc_number("\u{1b}]0"), "0");
        assert_eq!(osc_number("\u{1b}]000;"), "0");
        assert_eq!(osc_number("\u{9d}0010"), "10");
    }

    #[test]
    fn text_on_both_sides_of_a_picture_is_still_masked() {
        let text = format!("C:\\Users\\x \u{1b}Pq{SIXEL_BODY}\u{1b}\\ C:\\Users\\y\r\n");
        assert_eq!(
            run(&[&text], &none()),
            format!("{}  {}\r\n", dots(10), dots(10))
        );
    }
}
