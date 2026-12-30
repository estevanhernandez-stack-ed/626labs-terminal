//! The Stage's look, as the person sets it for a show.
//!
//! The person writes it by hand in `broadcast.json`, beside the cast and
//! Stand by:
//!
//! ```json
//! {"theme": {"ground": "#101418", "card": "#1b2430", "text": "#f5f7fa",
//!            "accent": "#ffb000", "accent2": "#ff4d6d", "voice2": "#7dffb2",
//!            "workText": 24}}
//! ```
//!
//! Each of the seven is optional. A colour is `#` and six hex digits.
//!
//! - `ground` is the Stage's ground, behind the cards.
//! - `card` is the colour of a card.
//! - `text` is the colour of the words.
//! - `accent` and `accent2` are the two ends of the Stage's line of colour:
//!   the first is the Host's colour too, the second the Builder's.
//! - `voice2` is the colour of a Host tab's second voice.
//! - `workText` is the size of the work row's text in px, 20 to 32. The
//!   row's cells and its mark grow with it.
//!
//! The Terminal makes the other colours of the Stage from these: the card
//! of the newest message, the lines round the cards, the softer words and
//! the ink on a name plate. So a theme is a few colours, and every colour
//! that shows was checked here.
//!
//! # The check
//!
//! A stream is read from far away and through a video encoder, so a theme
//! must keep the Stage readable. With the colours that the person did not
//! give taken from the Stage's own look:
//!
//! - The words stand out from the ground and from both cards by
//!   [`TEXT_MIN`] to 1.
//! - Each accent, the second voice's colour and the Driver's colour (a
//!   theme does not set that one) stand out from the ground and from both
//!   cards by [`MARK_MIN`] to 1.
//!
//! Two more rules hold for every theme that passes, because the Terminal
//! makes these colours itself:
//!
//! - The softer words stand out from the ground and the card by
//!   [`SOFT_MIN`] to 1. They are the words with some of the card's colour:
//!   less of it when the words are not bright or the ground is not dark.
//! - The ink on a name plate stands out from every plate by [`MARK_MIN`]
//!   to 1. It is the ground or the words, and every plate's colour stands
//!   out from the ground.
//!
//! The Driver's colour is light and fixed, and it is the colour of work
//! that is done. So the ground and the cards of a theme are dark: a light
//! Stage is not possible yet.
//!
//! A `theme` that fails the check, or has any other shape, gives nothing at
//! all: the Stage keeps its own look, and the window says so when the mode
//! goes on. The rest of the file still counts.
//!
//! # When it changes
//!
//! The file is read at start and at each toggle, as the aliases are. The
//! page takes a look only while the Stage is down, so no colour on a stream
//! changes at once (`stageTheme` in `ui/main.js`).

use serde::Serialize;
use serde_json::{Map, Value};

/// The least contrast of the words to what is behind them.
pub const TEXT_MIN: f64 = 7.0;
/// The least contrast of the softer words to what is behind them.
pub const SOFT_MIN: f64 = 4.5;
/// The least contrast of an accent, a line of colour or the ink on a name
/// plate: the Stage's text is 20 px and more, and its lines 3 px and more.
pub const MARK_MIN: f64 = 3.0;
/// The size of the work row's text in px: the least is the stream's least
/// size of text.
pub const WORK_TEXT: std::ops::RangeInclusive<u64> = 20..=32;

/// The seven entries. Any other makes the whole `theme` wrong.
const KEYS: [&str; 7] = [
    "ground", "card", "text", "accent", "accent2", "voice2", "workText",
];

/// What the window says when the entry was not used.
pub const NOT_USED: &str = "The \"theme\" entry in broadcast.json was not used. It can have ground, card, text, accent, accent2 and voice2 (each as # and six hex digits) and workText (20 to 32). The ground and the cards must be dark. The words must stand out from them by 7 to 1, and the accents by 3 to 1.";

/// A colour of the Stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

// The Stage's own look (`ui/style.css`; a test holds the two together).
const GROUND: Rgb = Rgb(0x09, 0x10, 0x23);
const CARD: Rgb = Rgb(0x10, 0x1f, 0x33);
const CARD_NOW: Rgb = Rgb(0x15, 0x2a, 0x40);
const TEXT: Rgb = Rgb(0xff, 0xff, 0xff);
const SOFT: Rgb = Rgb(0x7f, 0x8e, 0xa3);
const ACCENT: Rgb = Rgb(0x17, 0xd4, 0xfa);
const ACCENT_2: Rgb = Rgb(0xf2, 0x2f, 0x89);
const VOICE_2: Rgb = Rgb(0xff, 0xc8, 0x57);
/// The Driver's colour, and the colour of work that is done: a theme does
/// not set it.
const DRIVER: Rgb = Rgb(0x2e, 0xe6, 0xc9);

// How much of the words' colour is in a card's other colours, and how much
// of the card's colour is in the softer words (in hundredths for those: the
// softest takes less when it does not stand out, in steps of `SOFT_STEP`).
const IN_CARD_NOW: f64 = 0.06;
const IN_LINE: f64 = 0.14;
const IN_LINE_NOW: f64 = 0.22;
const IN_ALSO: u8 = 22;
const IN_MID: u8 = 36;
const IN_SOFT: u8 = 48;
const SOFT_STEP: usize = 4;

impl Rgb {
    /// `#` and six hex digits, in either case.
    pub fn parse(text: &str) -> Option<Rgb> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        Some(Rgb(part(0)?, part(2)?, part(4)?))
    }

    /// The form that the page takes: `#` and six lowercase hex digits.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// The relative luminance of WCAG 2: 0 for black, 1 for white.
    fn luminance(self) -> f64 {
        let linear = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    /// The contrast ratio of WCAG 2: 1 for the same colour, 21 for black
    /// and white.
    pub fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// This colour with `part` of `other` in it, 0 to 1.
    pub fn mix(self, other: Rgb, part: f64) -> Rgb {
        let one = |a: u8, b: u8| {
            let mixed = f64::from(a) * (1.0 - part) + f64::from(b) * part;
            // In 0 to 255 for a part in 0 to 1.
            mixed.round().clamp(0.0, 255.0) as u8
        };
        Rgb(
            one(self.0, other.0),
            one(self.1, other.1),
            one(self.2, other.2),
        )
    }
}

/// The colours that the person gave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub ground: Option<Rgb>,
    pub card: Option<Rgb>,
    pub text: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub accent2: Option<Rgb>,
    pub voice2: Option<Rgb>,
}

/// The Stage's look as the page takes it: each colour as `#rrggbb`, each
/// size in px. A part that is not there keeps the Stage's own value.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// The card of the newest message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_now: Option<String>,
    /// The line round a card, and round the newest one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_now: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Three softer colours of words, from near the words to far.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub also: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soft: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice2: Option<String>,
    /// The ink on a name plate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// The work row: its text, its cells and its mark, in px.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_text: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_cell: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_pulse: Option<u8>,
}

/// The look for the colours and the size that the person gave. `None` when
/// the colours fail the check.
pub fn look(given: &Given, work_text: Option<u8>) -> Option<Look> {
    let mut out = Look {
        work_text,
        work_cell: work_text.map(|n| n + 4),
        work_pulse: work_text.map(|n| n + 8),
        ..Look::default()
    };
    if *given == Given::default() {
        return Some(out);
    }
    let ground = given.ground.unwrap_or(GROUND);
    let card = given.card.unwrap_or(CARD);
    let text = given.text.unwrap_or(TEXT);
    let accent = given.accent.unwrap_or(ACCENT);
    let accent2 = given.accent2.unwrap_or(ACCENT_2);
    let voice2 = given.voice2.unwrap_or(VOICE_2);
    // The colours that the Terminal makes: only when a colour they are
    // made of was given. With neither, the Stage keeps its own.
    let made = given.card.is_some() || given.text.is_some();
    let card_now = if made {
        card.mix(text, IN_CARD_NOW)
    } else {
        CARD_NOW
    };
    // The softest words: as much of the card as leaves them readable. With
    // none of the card they are the words, which stand out more than that.
    let part = |hundredths: u8| f64::from(hundredths) / 100.0;
    let soft_ok = |soft: Rgb| [ground, card].iter().all(|b| soft.contrast(*b) >= SOFT_MIN);
    let in_soft = (0..=IN_SOFT)
        .rev()
        .step_by(SOFT_STEP)
        .find(|n| soft_ok(text.mix(card, part(*n))))
        .unwrap_or(0);
    // The Stage's own softer words stay while they can be read.
    let own_soft = !made && soft_ok(SOFT);
    let soft = if own_soft {
        SOFT
    } else {
        text.mix(card, part(in_soft))
    };
    // The ink on a name plate: the ground or the words, whichever stands
    // out more from the plate that shows it least. Every plate's colour
    // stands out from the ground, so one of the two always does.
    let plates = [accent, accent2, voice2, DRIVER, soft];
    let least = |ink: Rgb| {
        plates
            .iter()
            .map(|plate| ink.contrast(*plate))
            .fold(f64::INFINITY, f64::min)
    };
    let on = if least(ground) >= least(text) {
        ground
    } else {
        text
    };
    let behind = [ground, card, card_now];
    let marks = [accent, accent2, voice2, DRIVER];
    let readable = behind.iter().all(|b| text.contrast(*b) >= TEXT_MIN)
        && marks
            .iter()
            .all(|m| behind.iter().all(|b| m.contrast(*b) >= MARK_MIN));
    if !readable {
        return None;
    }
    out.ground = given.ground.map(Rgb::hex);
    out.card = given.card.map(Rgb::hex);
    out.text = given.text.map(Rgb::hex);
    out.accent = given.accent.map(Rgb::hex);
    out.accent2 = given.accent2.map(Rgb::hex);
    out.voice2 = given.voice2.map(Rgb::hex);
    out.on = Some(on.hex());
    if made {
        out.card_now = Some(card_now.hex());
        out.line = Some(card.mix(text, IN_LINE).hex());
        out.line_now = Some(card.mix(text, IN_LINE_NOW).hex());
    }
    if !own_soft {
        out.also = Some(text.mix(card, part(IN_ALSO.min(in_soft))).hex());
        out.mid = Some(text.mix(card, part(IN_MID.min(in_soft))).hex());
        out.soft = Some(soft.hex());
    }
    Some(out)
}

/// One colour: not there, or `#rrggbb`. `Err` for anything else.
fn colour(set: &Map<String, Value>, key: &str) -> Result<Option<Rgb>, ()> {
    match set.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Rgb::parse(text).map(Some).ok_or(()),
        Some(_) => Err(()),
    }
}

/// The size of the work row's text: not there, or a whole number of
/// [`WORK_TEXT`]. `Err` for anything else.
fn size(set: &Map<String, Value>) -> Result<Option<u8>, ()> {
    match set.get("workText") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|n| WORK_TEXT.contains(n))
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

/// The look of a file's fields. With no `theme` nothing is set. `None` when
/// `theme` is there with a wrong shape or fails the check: then nothing of
/// it is used.
pub fn read(fields: &Map<String, Value>) -> Option<Look> {
    match fields.get("theme") {
        None | Some(Value::Null) => Some(Look::default()),
        Some(Value::Object(set)) => {
            if set.keys().any(|key| !KEYS.contains(&key.as_str())) {
                return None;
            }
            let given = Given {
                ground: colour(set, "ground").ok()?,
                card: colour(set, "card").ok()?,
                text: colour(set, "text").ok()?,
                accent: colour(set, "accent").ok()?,
                accent2: colour(set, "accent2").ok()?,
                voice2: colour(set, "voice2").ok()?,
            };
            look(&given, size(set).ok()?)
        }
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).expect("an object")
    }

    fn theme(json: &str) -> Option<Look> {
        read(&fields(&format!("{{\"theme\": {json}}}")))
    }

    fn rgb(text: &str) -> Rgb {
        Rgb::parse(text).unwrap_or_else(|| panic!("{text}"))
    }

    /// Text with no white space.
    fn packed(text: &str) -> String {
        text.split_whitespace().collect()
    }

    #[test]
    fn a_colour_is_a_hash_and_six_hex_digits() {
        assert_eq!(Rgb::parse("#17d4fa"), Some(Rgb(0x17, 0xd4, 0xfa)));
        assert_eq!(Rgb::parse("#17D4FA"), Some(Rgb(0x17, 0xd4, 0xfa)));
        assert_eq!(Rgb::parse("#000000"), Some(Rgb(0, 0, 0)));
        for bad in [
            "",
            "#",
            "#fff",
            "#ffff",
            "#fffff",
            "#fffffff",
            "#ffffffff",
            "ffffff",
            "#gggggg",
            " #ffffff",
            "#ffffff ",
            "#ffffff;",
            "#ff ff ff",
            "#+fffff",
            "#\u{ff11}\u{ff11}\u{ff11}\u{ff11}\u{ff11}\u{ff11}",
            "red",
            "rgb(255,0,0)",
            "var(--cyan)",
            "url(x)",
            "#fff}body{",
        ] {
            assert_eq!(Rgb::parse(bad), None, "{bad:?}");
        }
        // The page gets the lowercase form only.
        assert_eq!(rgb("#17D4FA").hex(), "#17d4fa");
        assert_eq!(Rgb(0, 9, 255).hex(), "#0009ff");
    }

    #[test]
    fn the_contrast_is_the_ratio_of_wcag() {
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        assert!(near(rgb("#ffffff").contrast(rgb("#000000")), 21.0));
        assert!(near(rgb("#000000").contrast(rgb("#ffffff")), 21.0));
        assert!(near(rgb("#17d4fa").contrast(rgb("#17d4fa")), 1.0));
        // The Stage's own look, by the same sums done apart.
        assert!(near(TEXT.contrast(GROUND), 18.92));
        assert!(near(TEXT.contrast(CARD), 16.59));
        assert!(near(TEXT.contrast(CARD_NOW), 14.61));
        assert!(near(SOFT.contrast(CARD), 4.98));
        assert!(near(SOFT.contrast(GROUND), 5.68));
        assert!(near(ACCENT.contrast(GROUND), 10.66));
        assert!(near(ACCENT_2.contrast(CARD_NOW), 3.86));
        // A mix, with no tie in its rounding.
        let (black, white) = (Rgb(0, 0, 0), Rgb(255, 255, 255));
        assert_eq!(black.mix(white, 0.0), black);
        assert_eq!(black.mix(white, 1.0), white);
        assert_eq!(black.mix(white, IN_CARD_NOW).hex(), "#0f0f0f");
        assert_eq!(black.mix(white, IN_LINE).hex(), "#242424");
        assert_eq!(black.mix(white, IN_LINE_NOW).hex(), "#383838");
        assert_eq!(white.mix(black, 0.22).hex(), "#c7c7c7");
        assert_eq!(white.mix(black, 0.36).hex(), "#a3a3a3");
        assert_eq!(white.mix(black, 0.48).hex(), "#858585");
        assert_eq!((IN_ALSO, IN_MID, IN_SOFT, SOFT_STEP), (22, 36, 48, 4));
        assert_eq!(rgb("#102030").mix(rgb("#f0e0d0"), 0.5).hex(), "#808080");
    }

    #[test]
    fn with_no_theme_the_stage_keeps_its_own_look() {
        for json in [
            "{}",
            "{\"theme\": null}",
            "{\"theme\": {}}",
            "{\"on\": true}",
        ] {
            let look = read(&fields(json)).expect("nothing wrong");
            assert_eq!(look, Look::default(), "{json}");
            assert_eq!(serde_json::to_string(&look).unwrap(), "{}");
        }
        // Each entry of a theme may be null.
        assert_eq!(
            theme("{\"ground\": null, \"workText\": null}"),
            Some(Look::default())
        );
    }

    #[test]
    fn a_theme_gives_its_colours_and_the_ones_made_of_them() {
        let look = theme(
            "{\"ground\": \"#000000\", \"card\": \"#000000\", \"text\": \"#FFFFFF\", \
             \"accent\": \"#FFB000\", \"accent2\": \"#FF4D6D\", \"voice2\": \"#7DFFB2\", \
             \"workText\": 24}",
        )
        .expect("a good theme");
        assert_eq!(
            serde_json::to_string(&look).unwrap(),
            "{\"ground\":\"#000000\",\"card\":\"#000000\",\"cardNow\":\"#0f0f0f\",\
             \"line\":\"#242424\",\"lineNow\":\"#383838\",\"text\":\"#ffffff\",\
             \"also\":\"#c7c7c7\",\"mid\":\"#a3a3a3\",\"soft\":\"#858585\",\
             \"accent\":\"#ffb000\",\"accent2\":\"#ff4d6d\",\"voice2\":\"#7dffb2\",\
             \"on\":\"#000000\",\
             \"workText\":24,\"workCell\":28,\"workPulse\":32}"
        );
        // One colour alone: only that colour and the ink on a plate. The
        // colours that are made of a card and the words stay the Stage's.
        let one = theme("{\"accent\": \"#ffb000\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&one).unwrap(),
            "{\"accent\":\"#ffb000\",\"on\":\"#091023\"}"
        );
        let voice = theme("{\"voice2\": \"#7dffb2\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&voice).unwrap(),
            "{\"voice2\":\"#7dffb2\",\"on\":\"#091023\"}"
        );
        let ground = theme("{\"ground\": \"#14101c\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&ground).unwrap(),
            "{\"ground\":\"#14101c\",\"on\":\"#14101c\"}"
        );
        // A ground that the Stage's own softer words do not stand out from:
        // they are made again, lighter, and the cards stay the Stage's own.
        let grey = theme("{\"ground\": \"#3a3a3a\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&grey).unwrap(),
            "{\"ground\":\"#3a3a3a\",\"also\":\"#caced2\",\"mid\":\"#a9aeb6\",\
             \"soft\":\"#9fa5ad\",\"on\":\"#3a3a3a\"}"
        );
        assert!(SOFT.contrast(rgb("#3a3a3a")) < SOFT_MIN);
        // Lighter still: the three softer colours are one, and never softer
        // than the softest.
        let pale =
            theme("{\"ground\": \"#555555\", \"accent2\": \"#ffd166\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&pale).unwrap(),
            "{\"ground\":\"#555555\",\"also\":\"#cfd2d6\",\"mid\":\"#cfd2d6\",\
             \"soft\":\"#cfd2d6\",\"accent2\":\"#ffd166\",\"on\":\"#555555\"}"
        );
        // A card alone, and the words alone: the other colours of a card
        // and the softer words are made with the Stage's own for the rest.
        let card = theme("{\"card\": \"#000000\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&card).unwrap(),
            "{\"card\":\"#000000\",\"cardNow\":\"#0f0f0f\",\"line\":\"#242424\",\
             \"lineNow\":\"#383838\",\"also\":\"#c7c7c7\",\"mid\":\"#a3a3a3\",\
             \"soft\":\"#858585\",\"on\":\"#091023\"}"
        );
        let words = theme("{\"text\": \"#fff6e8\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&words).unwrap(),
            "{\"cardNow\":\"#1e2c3e\",\"line\":\"#313d4c\",\"lineNow\":\"#454e5b\",\
             \"text\":\"#fff6e8\",\"also\":\"#cac7c0\",\"mid\":\"#a9a9a7\",\
             \"soft\":\"#8c8f91\",\"on\":\"#091023\"}"
        );
        // The Stage's own colours, given as a theme, pass the check.
        let own = theme(
            "{\"ground\": \"#091023\", \"card\": \"#101f33\", \"text\": \"#ffffff\", \
             \"accent\": \"#17d4fa\", \"accent2\": \"#f22f89\"}",
        );
        assert!(own.is_some());
        // The size alone: no colour is set.
        for (n, cell, pulse) in [(20, 24, 28), (24, 28, 32), (32, 36, 40)] {
            let size = theme(&format!("{{\"workText\": {n}}}")).expect("a good size");
            assert_eq!(
                serde_json::to_string(&size).unwrap(),
                format!("{{\"workText\":{n},\"workCell\":{cell},\"workPulse\":{pulse}}}")
            );
        }
    }

    #[test]
    fn a_theme_that_is_hard_to_read_is_not_used() {
        for (why, json) in [
            (
                "grey words on a grey ground",
                "{\"ground\": \"#777777\", \"text\": \"#999999\"}",
            ),
            ("words like the card", "{\"card\": \"#eeeeee\"}"),
            ("dark words on the dark ground", "{\"text\": \"#223344\"}"),
            ("an accent like the ground", "{\"accent\": \"#0b1226\"}"),
            (
                "a second accent like the card",
                "{\"accent2\": \"#14243a\"}",
            ),
            (
                "a second voice like the ground",
                "{\"voice2\": \"#0b1226\"}",
            ),
            // It stands out from the ground and an older card, and not
            // from the newest card.
            (
                "a second voice that the newest card hides",
                "{\"voice2\": \"#6b6b6b\"}",
            ),
            // The Driver's colour is light: it does not show on a light
            // ground, with the Stage's accents or with accents that fit.
            (
                "a light ground",
                "{\"ground\": \"#ffffff\", \"card\": \"#f0f0f0\", \"text\": \"#000000\"}",
            ),
            (
                "a light Stage with accents that fit it",
                "{\"ground\": \"#ffffff\", \"card\": \"#f0f0f0\", \"text\": \"#000000\", \
                 \"accent\": \"#2563eb\", \"accent2\": \"#be185d\", \"voice2\": \"#7c3aed\"}",
            ),
            (
                "a ground like the Driver's colour",
                "{\"ground\": \"#2ee6c9\"}",
            ),
            (
                "words just under 7 to 1",
                "{\"ground\": \"#000000\", \"card\": \"#000000\", \"text\": \"#959595\"}",
            ),
        ] {
            assert_eq!(theme(json), None, "{why}");
        }
        // The edge of the words' check, from both sides.
        let on_black = |text: &str| Given {
            ground: Some(Rgb(0, 0, 0)),
            card: Some(Rgb(0, 0, 0)),
            text: Some(rgb(text)),
            ..Given::default()
        };
        assert!(rgb("#959595").contrast(Rgb(0, 0, 0).mix(rgb("#959595"), IN_CARD_NOW)) < TEXT_MIN);
        assert!(look(&on_black("#959595"), None).is_none());
        // Words that are not bright: the softer words take less of the
        // card, so they still stand out by 4.5 to 1.
        let grey = look(&on_black("#c0c0c0"), None).expect("words that stand out");
        assert_eq!(grey.soft.as_deref(), Some("#7b7b7b"));
        assert_eq!(grey.mid.as_deref(), Some("#7b7b7b"));
        assert_eq!(grey.also.as_deref(), Some("#969696"));
        assert!(rgb("#7b7b7b").contrast(Rgb(0, 0, 0)) >= SOFT_MIN);
        assert!(
            rgb("#c0c0c0")
                .mix(Rgb(0, 0, 0), 0.40)
                .contrast(Rgb(0, 0, 0))
                < SOFT_MIN
        );
        let dim = look(&on_black("#a0a0a0"), None).expect("words that stand out");
        assert_eq!(dim.soft.as_deref(), Some("#7a7a7a"));
        assert_eq!(dim.also.as_deref(), Some("#7d7d7d"));
        // A size is kept out with the colours: nothing of a bad theme is
        // used.
        assert_eq!(theme("{\"text\": \"#223344\", \"workText\": 24}"), None);
        assert_eq!((TEXT_MIN, SOFT_MIN, MARK_MIN), (7.0, 4.5, 3.0));
    }

    #[test]
    fn a_theme_of_any_other_shape_is_not_used() {
        for json in [
            "\"dark\"",
            "[]",
            "true",
            "7",
            "{\"colour\": \"#ffffff\"}",
            "{\"Ground\": \"#000000\"}",
            "{\"ground\": \"#000000\", \"font\": \"Comic Sans\"}",
            "{\"ground\": \"#000\"}",
            "{\"ground\": \"black\"}",
            "{\"ground\": 0}",
            "{\"ground\": [0, 0, 0]}",
            "{\"text\": \"#ffffff; background: url(x)\"}",
            "{\"accent\": \"var(--magenta)\"}",
            "{\"workText\": 19}",
            "{\"workText\": 33}",
            "{\"workText\": 24.5}",
            "{\"workText\": -24}",
            "{\"workText\": \"24\"}",
            "{\"workText\": \"24px\"}",
            "{\"workText\": true}",
            "{\"workCell\": 30}",
            "{\"cardNow\": \"#000000\"}",
            "{\"on\": \"#000000\"}",
        ] {
            assert_eq!(theme(json), None, "{json}");
        }
        assert_eq!(WORK_TEXT, 20..=32);
        // The line for the window: fixed, plain, with no path.
        assert!(NOT_USED.is_ascii() && NOT_USED.ends_with('.'));
        assert!(!NOT_USED.contains('\\') && !NOT_USED.contains('/') && !NOT_USED.contains('{'));
        assert!(NOT_USED.starts_with("The \"theme\" entry in broadcast.json was not used."));
        assert!(NOT_USED.contains("The ground and the cards must be dark."));
        for key in KEYS {
            assert!(NOT_USED.contains(key), "{key}");
        }
    }

    /// The colour that shows for a part: the look's, or the Stage's own.
    fn shown(part: &Option<String>, own: Rgb) -> Rgb {
        part.as_deref().map_or(own, rgb)
    }

    #[test]
    fn every_look_that_passes_can_be_read_from_what_the_page_gets() {
        let tones = [
            "#000000", "#091023", "#14101c", "#1b2430", "#3a3a3a", "#555555", "#6b6b6b", "#959595",
            "#c0c0c0", "#ffffff", "#ffb000", "#2ee6c9", "#7dffb2", "#f22f89",
        ];
        let some = |text: &str| Some(rgb(text));
        let mut themes = vec![Given::default()];
        for a in tones {
            themes.push(Given {
                ground: some(a),
                ..Given::default()
            });
            themes.push(Given {
                card: some(a),
                ..Given::default()
            });
            themes.push(Given {
                text: some(a),
                ..Given::default()
            });
            themes.push(Given {
                accent: some(a),
                ..Given::default()
            });
            themes.push(Given {
                voice2: some(a),
                ..Given::default()
            });
            for b in tones {
                themes.push(Given {
                    ground: some(a),
                    accent2: some(b),
                    ..Given::default()
                });
                for c in tones {
                    themes.push(Given {
                        ground: some(a),
                        card: some(b),
                        text: some(c),
                        ..Given::default()
                    });
                }
            }
        }
        let mut passed = 0;
        for given in &themes {
            let Some(look) = look(given, None) else {
                continue;
            };
            passed += 1;
            // Only what the page gets, with the Stage's own for the rest.
            let ground = shown(&look.ground, GROUND);
            let card = shown(&look.card, CARD);
            let card_now = shown(&look.card_now, CARD_NOW);
            let text = shown(&look.text, TEXT);
            let soft = shown(&look.soft, SOFT);
            let also = shown(&look.also, rgb("#b4c0cf"));
            let mid = shown(&look.mid, rgb("#a4aebd"));
            let ink = shown(&look.on, rgb("#0f1f31"));
            let marks = [
                shown(&look.accent, ACCENT),
                shown(&look.accent2, ACCENT_2),
                shown(&look.voice2, VOICE_2),
                DRIVER,
            ];
            for behind in [ground, card, card_now] {
                assert!(text.contrast(behind) >= TEXT_MIN, "words {given:?}");
                for mark in marks {
                    assert!(mark.contrast(behind) >= MARK_MIN, "mark {given:?}");
                }
            }
            for behind in [ground, card] {
                for words in [soft, mid, also] {
                    assert!(words.contrast(behind) >= SOFT_MIN, "softer {given:?}");
                }
            }
            for plate in marks.into_iter().chain([soft]) {
                assert!(ink.contrast(plate) >= MARK_MIN, "ink {given:?}");
            }
            // The softer words keep their order, and a card that the theme
            // made keeps the lines round it.
            assert!(also.contrast(card) >= mid.contrast(card), "{given:?}");
            assert!(mid.contrast(card) >= soft.contrast(card), "{given:?}");
            assert_eq!(look.soft.is_some(), look.also.is_some(), "{given:?}");
            assert_eq!(look.soft.is_some(), look.mid.is_some(), "{given:?}");
            assert_eq!(look.card_now.is_some(), look.line.is_some(), "{given:?}");
            assert_eq!(
                look.card_now.is_some(),
                look.line_now.is_some(),
                "{given:?}"
            );
        }
        // Enough of them pass and enough do not, so the loop checks both.
        assert!(
            passed >= 100 && themes.len() - passed >= 1000,
            "{passed} of {}",
            themes.len()
        );
    }

    #[test]
    fn the_stage_s_own_look_here_is_the_one_of_the_style_sheet() {
        let css = packed(include_str!("../../ui/style.css"));
        // The page's tokens that the Stage reads.
        for (token, colour) in [
            ("--fg-1", TEXT),
            ("--cyan", ACCENT),
            ("--magenta", ACCENT_2),
            ("--teal", DRIVER),
        ] {
            assert!(
                css.contains(&format!("{token}:{};", colour.hex())),
                "{token}"
            );
        }
        // The Stage's variables: each reads the theme's, and falls back to
        // the Stage's own colour.
        for (rule, colour) in [
            ("--veil:var(--st-ground,{});", GROUND),
            ("--card:var(--st-card,{});", CARD),
            ("--card:var(--st-card-now,{});", CARD_NOW),
            ("--role:var(--st-soft,{});", SOFT),
            ("--state:var(--st-soft,{});", SOFT),
            ("--fg-1:var(--st-text,{});", TEXT),
            ("--cyan:var(--st-accent,{});", ACCENT),
            ("--magenta:var(--st-accent-2,{});", ACCENT_2),
            ("--voice-2,{})", VOICE_2),
            ("--voice-2:var(--st-voice-2,{});", VOICE_2),
        ] {
            let rule = rule.replace("{}", &colour.hex());
            assert!(css.contains(&rule), "{rule}");
        }
        assert!(css.contains(&format!("--role:{};", DRIVER.hex())));
        assert!(css.contains(&format!(".stage.s-done{{--state:{};}}", DRIVER.hex())));
        // The softer words, the ink on a plate and the lines round a card.
        for rule in [
            "--fg-2:var(--st-also,#c4cdda);",
            "--fg-3:var(--st-mid,#a4aebd);",
            "--bg-0:var(--st-on,#0f1f31);",
            "border:3pxsolidvar(--st-line,#22364d);",
            "border-color:var(--st-line-now,#33485f);",
            "color:var(--st-also,#b4c0cf);",
            "color:var(--st-soft,#7f8ea3);",
        ] {
            assert!(css.contains(rule), "{rule}");
        }
        // The line of colour is made again in the layer, from its accents.
        assert_eq!(
            css.matches("--gradient:linear-gradient(135deg,var(--cyan)0%,var(--magenta)100%);")
                .count(),
            2
        );
        assert!(css.contains(
            "--work-text:var(--st-work-text,20px);--work-cell:var(--st-work-cell,24px);--work-pulse:var(--st-work-pulse,28px);"
        ));
        // No rule outside the Stage's reads a theme's variable, and the
        // Stage's page sets none.
        for line in include_str!("../../ui/style.css").lines() {
            if line.contains("--st-") {
                assert!(line.starts_with(".stage"), "{line}");
            }
        }
        assert!(!include_str!("../../ui/stage.js").contains("--st-"));
    }

    #[test]
    fn the_page_sets_the_look_by_fixed_names_while_the_stage_is_down() {
        let js = packed(include_str!("../../ui/main.js"));
        // Every part of a look has its variable, and no other name is set.
        let full = Look {
            ground: Some(String::new()),
            card: Some(String::new()),
            card_now: Some(String::new()),
            line: Some(String::new()),
            line_now: Some(String::new()),
            text: Some(String::new()),
            also: Some(String::new()),
            mid: Some(String::new()),
            soft: Some(String::new()),
            accent: Some(String::new()),
            accent2: Some(String::new()),
            voice2: Some(String::new()),
            on: Some(String::new()),
            work_text: Some(0),
            work_cell: Some(0),
            work_pulse: Some(0),
        };
        let json = serde_json::to_value(&full).unwrap();
        let parts = json.as_object().unwrap();
        assert_eq!(parts.len(), 16);
        assert!(js.contains(
            "varTHEME={ground:\"--st-ground\",card:\"--st-card\",cardNow:\"--st-card-now\",line:\"--st-line\",lineNow:\"--st-line-now\",text:\"--st-text\",also:\"--st-also\",mid:\"--st-mid\",soft:\"--st-soft\",accent:\"--st-accent\",accent2:\"--st-accent-2\",voice2:\"--st-voice-2\",on:\"--st-on\",};\
             varTHEME_PX={workText:\"--st-work-text\",workCell:\"--st-work-cell\",workPulse:\"--st-work-pulse\",};"
        ));
        for part in parts.keys() {
            assert!(js.contains(&format!("{part}:\"--st-")), "{part}");
        }
        assert_eq!(js.matches("\"--st-").count(), 16);
        // The page checks each value again, and takes off what is not set.
        assert!(js.contains(
            "functionstageTheme(look){varroot=document.documentElement;\
             Object.keys(THEME).forEach(function(key){varvalue=look?look[key]:null;\
             if(typeofvalue===\"string\"&&/^#[0-9a-f]{6}$/.test(value))root.style.setProperty(THEME[key],value);\
             elseroot.style.removeProperty(THEME[key]);});\
             Object.keys(THEME_PX).forEach(function(key){varn=look?look[key]:null;\
             if(typeofn===\"number\"&&n>=20&&n<=40&&Math.floor(n)===n)root.style.setProperty(THEME_PX[key],n+\"px\");\
             elseroot.style.removeProperty(THEME_PX[key]);});}"
        ));
        // Only while the Stage is down: at the start and when the mode
        // goes on, before the Stage hears of it. Never while it is on air.
        assert!(js.contains("if(!was)stageTheme(view.theme);"));
        assert_eq!(js.matches("stageTheme(").count(), 2);
        let at = |needle: &str| js.find(needle).unwrap_or_else(|| panic!("{needle}"));
        assert!(at("if(!was)stageTheme(view.theme);") < at("window.Stage.mode(broadcast.on);"));
        assert_eq!(js.matches("setProperty(").count(), 2);
        assert_eq!(js.matches("removeProperty(").count(), 2);
    }
}
