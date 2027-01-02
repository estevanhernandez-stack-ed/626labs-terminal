//! The Stage's look, as the person sets it for a show.
//!
//! The person writes it by hand in `broadcast.json`, beside the cast and
//! Stand by:
//!
//! ```json
//! {"theme": {"ground": "#101418", "card": "#1b2430", "text": "#f5f7fa",
//!            "accent": "#ffb000", "accent2": "#ff4d6d", "voice2": "#7dffb2",
//!            "driver": "#5eead4", "workText": 24}}
//! ```
//!
//! Each of the eight is optional. A colour is `#` and six hex digits.
//!
//! Or the person takes a look that the Terminal has by name:
//!
//! ```json
//! {"theme": "ember"}
//! {"theme": {"preset": "paper", "accent": "#0057b8", "workText": 24}}
//! ```
//!
//! The names are in [`PRESETS`]: four dark looks and two light ones. With
//! `preset` the look's colours stand for the ones that the person did not
//! give. A look by name goes through the check like any other theme, with
//! the person's own colours in it.
//!
//! - `ground` is the Stage's ground, behind the cards.
//! - `card` is the colour of a card.
//! - `text` is the colour of the words.
//! - `accent` and `accent2` are the two ends of the Stage's line of colour:
//!   the first is the Host's colour too, the second the Builder's.
//! - `voice2` is the colour of a Host tab's second voice.
//! - `driver` is the Driver's colour, and the colour of work that is done.
//! - `workText` is the size of the work row's text in px, 20 to 32. The
//!   row's cells and its mark grow with it.
//!
//! The Terminal makes the other colours of the Stage from these: the card
//! of the newest message, the lines round the cards, the softer words, the
//! ink on a name plate and the track of a figure's bar. So a theme is a few
//! colours, and every colour that shows was checked here.
//!
//! # The check
//!
//! A stream is read from far away and through a video encoder, so a theme
//! must keep the Stage readable. With the colours that the person did not
//! give taken from the Stage's own look:
//!
//! - The words stand out from the ground and from both cards by
//!   [`TEXT_MIN`] to 1.
//! - Each accent, the second voice's colour and the Driver's colour stand
//!   out from the ground and from both cards by [`MARK_MIN`] to 1.
//!
//! Two more rules hold for every theme that passes, because the Terminal
//! makes these colours itself:
//!
//! - The softer words stand out from the ground and the card by
//!   [`SOFT_MIN`] to 1. They are the words with some of the card's colour:
//!   less of it when the words are not bright or the ground is not dark.
//! - The ink on a name plate stands out from every plate by [`MARK_MIN`]
//!   to 1. It is the ground's colour, and every plate's colour stands out
//!   from the ground.
//!
//! # A light Stage
//!
//! The check does not ask which side is the light one. Light words on a
//! dark ground pass, and so do dark words on a light ground. The Stage's
//! own colours are made for a dark ground: its words are white and its
//! accents are light. So a theme with a light ground gives every colour.
//!
//! A ground is light when black stands out from it more than white does.
//! The tab under the Stage is dark, so a light Stage that comes or goes
//! changes the brightness of the whole picture. It does that in
//! [`FADE_LIGHT`] ms, and not in the 600 ms of a dark one.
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

/// The time in ms in which a Stage with a light ground comes and goes. A
/// dark one takes 600, the least for a stream.
pub const FADE_LIGHT: u16 = 900;

/// The nine entries. Any other makes the whole `theme` wrong.
const KEYS: [&str; 9] = [
    "preset", "ground", "card", "text", "accent", "accent2", "voice2", "driver", "workText",
];

/// What the window says when the entry was not used.
pub const NOT_USED: &str = "The \"theme\" entry in broadcast.json was not used. It can be the name of a look: ember, pine, grape, slate, paper or daybreak. Or it can have preset (one of those names), ground, card, text, accent, accent2, voice2 and driver (each as # and six hex digits) and workText (20 to 32). The words must stand out from the ground and the cards by 7 to 1, and the other colours by 3 to 1. A light ground needs every colour.";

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
/// The Driver's colour, and the colour of work that is done.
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
/// How much of the words' colour is in the track of a figure's bar. The
/// track lies on the ground.
const IN_TRACK: f64 = 0.10;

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

    /// True for a colour that black stands out from more than white does.
    pub fn light(self) -> bool {
        self.contrast(Rgb(0, 0, 0)) > self.contrast(Rgb(255, 255, 255))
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
    pub driver: Option<Rgb>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    /// The ink on a name plate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// The track of a figure's bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    /// The work row: its text, its cells and its mark, in px.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_text: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_cell: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_pulse: Option<u8>,
    /// The time of the Stage's own fade in ms, when it is not the usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade: Option<u16>,
}

/// A colour of a look that the Terminal has by name.
const fn tone(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Every colour of a look: the ground, a card, the words, the two accents,
/// the second voice and the Driver.
const fn full(colours: [u32; 7]) -> Given {
    Given {
        ground: Some(tone(colours[0])),
        card: Some(tone(colours[1])),
        text: Some(tone(colours[2])),
        accent: Some(tone(colours[3])),
        accent2: Some(tone(colours[4])),
        voice2: Some(tone(colours[5])),
        driver: Some(tone(colours[6])),
    }
}

/// The looks that the Terminal has by name: four dark, then two light.
/// Each gives every colour, and its four marks are four hues, so two roles
/// never look alike. A test holds each to more than the check asks.
pub const PRESETS: [(&str, Given); 6] = [
    // Warm: amber and coral on a dark plum.
    (
        "ember",
        full([
            0x14101c, 0x221a2e, 0xfff6e8, 0xffb000, 0xff6b81, 0x7dffb2, 0x7cc7ff,
        ]),
    ),
    // Green: mint and gold on a dark forest.
    (
        "pine",
        full([
            0x06140f, 0x0e2219, 0xf1fff8, 0x7dffb2, 0xffd166, 0xc4b5fd, 0xff7a90,
        ]),
    ),
    // Purple: violet and pink on a dark grape.
    (
        "grape",
        full([
            0x150d24, 0x21163a, 0xf6f0ff, 0xc49bff, 0xff7ac3, 0xffd166, 0x5eead4,
        ]),
    ),
    // Neutral: sky and orange on a dark grey.
    (
        "slate",
        full([
            0x12161c, 0x1c222b, 0xf2f5f8, 0x7cc7ff, 0xffb86b, 0xb8f28a, 0xf58fb0,
        ]),
    ),
    // Light: navy ink on a warm white.
    (
        "paper",
        full([
            0xf7f5f0, 0xebe7df, 0x16202e, 0x1d4ed8, 0xa8154f, 0x92400e, 0x0b6159,
        ]),
    ),
    // Light: deep brown on a warm cream.
    (
        "daybreak",
        full([
            0xfff4e6, 0xffe8cf, 0x2a1a12, 0xa63a0a, 0x7e22ce, 0x1d4ed8, 0x03644c,
        ]),
    ),
];

/// The colours of a look by its name, in either case.
pub fn preset(name: &str) -> Option<Given> {
    PRESETS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, colours)| *colours)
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
    let driver = given.driver.unwrap_or(DRIVER);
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
    let behind = [ground, card, card_now];
    let marks = [accent, accent2, voice2, driver];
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
    out.driver = given.driver.map(Rgb::hex);
    // The ink on a name plate is the ground's colour: every plate's colour
    // stands out from the ground (the check above, and the softer words).
    out.on = Some(ground.hex());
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
    // The track of a figure's bar is the ground with some of the words in
    // it. With neither given, the Stage keeps its own.
    if given.ground.is_some() || given.text.is_some() {
        out.track = Some(ground.mix(text, IN_TRACK).hex());
    }
    if ground.light() {
        out.fade = Some(FADE_LIGHT);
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
        // A look by its name.
        Some(Value::String(name)) => look(&preset(name)?, None),
        Some(Value::Object(set)) => {
            if set.keys().any(|key| !KEYS.contains(&key.as_str())) {
                return None;
            }
            // A look by its name stands for the colours that are not given.
            let base = match set.get("preset") {
                None | Some(Value::Null) => Given::default(),
                Some(Value::String(name)) => preset(name)?,
                Some(_) => return None,
            };
            let given = Given {
                ground: colour(set, "ground").ok()?.or(base.ground),
                card: colour(set, "card").ok()?.or(base.card),
                text: colour(set, "text").ok()?.or(base.text),
                accent: colour(set, "accent").ok()?.or(base.accent),
                accent2: colour(set, "accent2").ok()?.or(base.accent2),
                voice2: colour(set, "voice2").ok()?.or(base.voice2),
                driver: colour(set, "driver").ok()?.or(base.driver),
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
             \"driver\": \"#5EEAD4\", \"workText\": 24}",
        )
        .expect("a good theme");
        assert_eq!(
            serde_json::to_string(&look).unwrap(),
            "{\"ground\":\"#000000\",\"card\":\"#000000\",\"cardNow\":\"#0f0f0f\",\
             \"line\":\"#242424\",\"lineNow\":\"#383838\",\"text\":\"#ffffff\",\
             \"also\":\"#c7c7c7\",\"mid\":\"#a3a3a3\",\"soft\":\"#858585\",\
             \"accent\":\"#ffb000\",\"accent2\":\"#ff4d6d\",\"voice2\":\"#7dffb2\",\
             \"driver\":\"#5eead4\",\"on\":\"#000000\",\"track\":\"#1a1a1a\",\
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
        let driver = theme("{\"driver\": \"#5eead4\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&driver).unwrap(),
            "{\"driver\":\"#5eead4\",\"on\":\"#091023\"}"
        );
        let ground = theme("{\"ground\": \"#14101c\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&ground).unwrap(),
            "{\"ground\":\"#14101c\",\"on\":\"#14101c\",\"track\":\"#2c2833\"}"
        );
        // A ground that the Stage's own softer words do not stand out from:
        // they are made again, lighter, and the cards stay the Stage's own.
        let grey = theme("{\"ground\": \"#3a3a3a\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&grey).unwrap(),
            "{\"ground\":\"#3a3a3a\",\"also\":\"#caced2\",\"mid\":\"#a9aeb6\",\
             \"soft\":\"#9fa5ad\",\"on\":\"#3a3a3a\",\"track\":\"#4e4e4e\"}"
        );
        assert!(SOFT.contrast(rgb("#3a3a3a")) < SOFT_MIN);
        // Lighter still: the three softer colours are one, and never softer
        // than the softest.
        let pale =
            theme("{\"ground\": \"#555555\", \"accent2\": \"#ffd166\"}").expect("a good theme");
        assert_eq!(
            serde_json::to_string(&pale).unwrap(),
            "{\"ground\":\"#555555\",\"also\":\"#cfd2d6\",\"mid\":\"#cfd2d6\",\
             \"soft\":\"#cfd2d6\",\"accent2\":\"#ffd166\",\"on\":\"#555555\",\
             \"track\":\"#666666\"}"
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
             \"soft\":\"#8c8f91\",\"on\":\"#091023\",\"track\":\"#222737\"}"
        );
        // The Stage's own colours, given as a theme, pass the check. The
        // track is then the one of the style sheet: white at a tenth, on
        // the ground.
        let own = theme(
            "{\"ground\": \"#091023\", \"card\": \"#101f33\", \"text\": \"#ffffff\", \
             \"accent\": \"#17d4fa\", \"accent2\": \"#f22f89\", \"driver\": \"#2ee6c9\"}",
        )
        .expect("the Stage's own");
        assert_eq!(own.track.as_deref(), Some("#222839"));
        assert_eq!(own.fade, None);
        assert_eq!(IN_TRACK, 0.10);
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
    fn a_look_has_a_name() {
        let names: Vec<&str> = PRESETS.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            ["ember", "pine", "grape", "slate", "paper", "daybreak"]
        );
        for (name, colours) in PRESETS {
            // The name alone, the name in an entry, and the colours written
            // out give one look.
            let by_name = read(&fields(&format!("{{\"theme\": \"{name}\"}}")));
            let by_entry = theme(&format!("{{\"preset\": \"{name}\"}}"));
            let written = look(&colours, None);
            assert!(by_name.is_some(), "{name}");
            assert_eq!(by_name, by_entry, "{name}");
            assert_eq!(by_name, written, "{name}");
            // In either case, as a colour is.
            let upper = name.to_uppercase();
            assert_eq!(
                read(&fields(&format!("{{\"theme\": \"{upper}\"}}"))),
                by_name
            );
            assert_eq!(theme(&format!("{{\"preset\": \"{upper}\"}}")), by_name);
            assert_eq!(preset(name), Some(colours));
            // The window's line names it, and a name is plain letters.
            assert!(NOT_USED.contains(name), "{name}");
            assert!(name.bytes().all(|b| b.is_ascii_lowercase()), "{name}");
            // Every colour is given.
            let all = [
                colours.ground,
                colours.card,
                colours.text,
                colours.accent,
                colours.accent2,
                colours.voice2,
                colours.driver,
            ];
            assert!(all.iter().all(Option::is_some), "{name}");
        }
        assert_eq!(tone(0x14101c), Rgb(0x14, 0x10, 0x1c));
        assert_eq!(tone(0xfff6e8), Rgb(0xff, 0xf6, 0xe8));
        // A name that is not in the list sets nothing, in both places.
        for name in [
            "neon", "", " ember", "ember ", "embers", "dark", "light", "#14101c",
        ] {
            assert_eq!(
                read(&fields(&format!("{{\"theme\": \"{name}\"}}"))),
                None,
                "{name}"
            );
            assert_eq!(
                theme(&format!("{{\"preset\": \"{name}\"}}")),
                None,
                "{name}"
            );
            assert_eq!(preset(name), None, "{name}");
        }
        for json in [
            "{\"preset\": 7}",
            "{\"preset\": true}",
            "{\"preset\": [\"ember\"]}",
            "{\"preset\": {\"name\": \"ember\"}}",
            "{\"Preset\": \"ember\"}",
            "{\"preset\": \"ember\", \"font\": \"Comic Sans\"}",
            "{\"preset\": \"ember\", \"accent\": \"amber\"}",
            "{\"preset\": \"ember\", \"workText\": 19}",
        ] {
            assert_eq!(theme(json), None, "{json}");
        }
        // No name, or null: the entry is as it was without one.
        assert_eq!(
            theme("{\"preset\": null, \"ground\": \"#14101c\"}"),
            theme("{\"ground\": \"#14101c\"}")
        );
        assert_eq!(theme("{\"preset\": null}"), Some(Look::default()));
    }

    #[test]
    fn a_look_by_name_takes_the_person_s_own_colours() {
        let ember = theme("{\"preset\": \"ember\"}").expect("a look");
        let mine = theme("{\"preset\": \"ember\", \"accent\": \"#00E5FF\", \"workText\": 24}")
            .expect("a look with one colour of the person's");
        // Only what that colour and the size set is another.
        assert_eq!(mine.accent.as_deref(), Some("#00e5ff"));
        assert_eq!(
            (mine.work_text, mine.work_cell, mine.work_pulse),
            (Some(24), Some(28), Some(32))
        );
        assert_eq!(
            Look {
                accent: ember.accent.clone(),
                work_text: None,
                work_cell: None,
                work_pulse: None,
                ..mine
            },
            ember
        );
        // Each of the seven colours can be the person's.
        for key in [
            "ground", "card", "text", "accent", "accent2", "voice2", "driver",
        ] {
            let look = theme(&format!(
                "{{\"preset\": \"ember\", \"{key}\": \"#ffffff\"}}"
            ));
            let written = {
                let mut colours = preset("ember").unwrap();
                let white = Some(Rgb(255, 255, 255));
                match key {
                    "ground" => colours.ground = white,
                    "card" => colours.card = white,
                    "text" => colours.text = white,
                    "accent" => colours.accent = white,
                    "accent2" => colours.accent2 = white,
                    "voice2" => colours.voice2 = white,
                    _ => colours.driver = white,
                }
                super::look(&colours, None)
            };
            assert_eq!(look, written, "{key}");
            // White for the ground or a card of a dark look cannot be read.
            assert_eq!(look.is_none(), key == "ground" || key == "card", "{key}");
        }
        // The check is on the whole: a colour of the person's that the
        // look's words do not stand out from sets nothing at all.
        assert_eq!(
            theme("{\"preset\": \"paper\", \"text\": \"#ffffff\"}"),
            None
        );
        assert_eq!(
            theme("{\"preset\": \"paper\", \"accent\": \"#ffe600\"}"),
            None
        );
        assert_eq!(
            theme("{\"preset\": \"ember\", \"accent\": \"#14101c\", \"workText\": 24}"),
            None
        );
    }

    #[test]
    fn a_look_by_name_has_more_room_than_the_check_asks() {
        let (mut dark, mut light) = (0, 0);
        for (name, colours) in PRESETS {
            let look = look(&colours, None).unwrap_or_else(|| panic!("{name}"));
            let part = |text: &Option<String>| rgb(text.as_deref().expect(name));
            let ground = part(&look.ground);
            let behind = [ground, part(&look.card), part(&look.card_now)];
            let marks = [
                part(&look.accent),
                part(&look.accent2),
                part(&look.voice2),
                part(&look.driver),
            ];
            // Words 10 to 1 and marks 4.5 to 1: a stream's encoder takes
            // some of the contrast away.
            for b in behind {
                assert!(part(&look.text).contrast(b) >= 10.0, "{name} words");
                for mark in marks {
                    assert!(mark.contrast(b) >= 4.5, "{name} mark");
                }
            }
            // A bar stands out from its track by as much.
            for bar in marks {
                assert!(bar.contrast(part(&look.track)) >= 4.5, "{name} bar");
            }
            // No two marks are near each other: a role is known by its
            // colour.
            for (i, a) in marks.iter().enumerate() {
                for b in &marks[i + 1..] {
                    let far = (i32::from(a.0) - i32::from(b.0)).abs()
                        + (i32::from(a.1) - i32::from(b.1)).abs()
                        + (i32::from(a.2) - i32::from(b.2)).abs();
                    assert!(far >= 120, "{name} {a:?} {b:?} {far}");
                }
            }
            // A card shows on the ground, by a little.
            assert!(behind[1].contrast(ground) >= 1.08, "{name} card");
            if ground.light() {
                light += 1;
                assert_eq!(look.fade, Some(FADE_LIGHT), "{name}");
            } else {
                dark += 1;
                assert_eq!(look.fade, None, "{name}");
            }
        }
        assert_eq!((dark, light), (4, 2));
        // The dark ones come first, as the window's line has them.
        assert!(PRESETS[..4].iter().all(|(_, c)| !c.ground.unwrap().light()));
        assert!(PRESETS[4..].iter().all(|(_, c)| c.ground.unwrap().light()));
    }

    /// The six looks, as the page gets them. A change of a colour in the
    /// table shows here, and in the pictures of the looks in the notes.
    #[test]
    fn a_look_by_name_is_these_colours() {
        let looks = [
            (
                "ember",
                "{\"ground\":\"#14101c\",\"card\":\"#221a2e\",\"cardNow\":\"#2f2739\",\
                 \"line\":\"#413948\",\"lineNow\":\"#534a57\",\"text\":\"#fff6e8\",\
                 \"also\":\"#cec6bf\",\"mid\":\"#afa7a5\",\"soft\":\"#958c8f\",\
                 \"accent\":\"#ffb000\",\"accent2\":\"#ff6b81\",\"voice2\":\"#7dffb2\",\
                 \"driver\":\"#7cc7ff\",\"on\":\"#14101c\",\"track\":\"#2c2730\"}",
            ),
            (
                "pine",
                "{\"ground\":\"#06140f\",\"card\":\"#0e2219\",\"cardNow\":\"#1c2f26\",\
                 \"line\":\"#2e4138\",\"lineNow\":\"#40534a\",\"text\":\"#f1fff8\",\
                 \"also\":\"#bfcec7\",\"mid\":\"#9fafa8\",\"soft\":\"#84958d\",\
                 \"accent\":\"#7dffb2\",\"accent2\":\"#ffd166\",\"voice2\":\"#c4b5fd\",\
                 \"driver\":\"#ff7a90\",\"on\":\"#06140f\",\"track\":\"#1e2c26\"}",
            ),
            (
                "grape",
                "{\"ground\":\"#150d24\",\"card\":\"#21163a\",\"cardNow\":\"#2e2346\",\
                 \"line\":\"#3f3556\",\"lineNow\":\"#504665\",\"text\":\"#f6f0ff\",\
                 \"also\":\"#c7c0d4\",\"mid\":\"#a9a2b8\",\"soft\":\"#9087a0\",\
                 \"accent\":\"#c49bff\",\"accent2\":\"#ff7ac3\",\"voice2\":\"#ffd166\",\
                 \"driver\":\"#5eead4\",\"on\":\"#150d24\",\"track\":\"#2c243a\"}",
            ),
            (
                "slate",
                "{\"ground\":\"#12161c\",\"card\":\"#1c222b\",\"cardNow\":\"#292f37\",\
                 \"line\":\"#3a4048\",\"lineNow\":\"#4b5058\",\"text\":\"#f2f5f8\",\
                 \"also\":\"#c3c7cb\",\"mid\":\"#a5a9ae\",\"soft\":\"#8b9096\",\
                 \"accent\":\"#7cc7ff\",\"accent2\":\"#ffb86b\",\"voice2\":\"#b8f28a\",\
                 \"driver\":\"#f58fb0\",\"on\":\"#12161c\",\"track\":\"#282c32\"}",
            ),
            (
                "paper",
                "{\"ground\":\"#f7f5f0\",\"card\":\"#ebe7df\",\"cardNow\":\"#dedbd4\",\
                 \"line\":\"#cdcbc6\",\"lineNow\":\"#bcbbb8\",\"text\":\"#16202e\",\
                 \"also\":\"#454c55\",\"mid\":\"#63686e\",\"soft\":\"#63686e\",\
                 \"accent\":\"#1d4ed8\",\"accent2\":\"#a8154f\",\"voice2\":\"#92400e\",\
                 \"driver\":\"#0b6159\",\"on\":\"#f7f5f0\",\"track\":\"#e1e0dd\",\
                 \"fade\":900}",
            ),
            (
                "daybreak",
                "{\"ground\":\"#fff4e6\",\"card\":\"#ffe8cf\",\"cardNow\":\"#f2dcc4\",\
                 \"line\":\"#e1cbb5\",\"lineNow\":\"#d0bba5\",\"text\":\"#2a1a12\",\
                 \"also\":\"#59473c\",\"mid\":\"#776456\",\"soft\":\"#776456\",\
                 \"accent\":\"#a63a0a\",\"accent2\":\"#7e22ce\",\"voice2\":\"#1d4ed8\",\
                 \"driver\":\"#03644c\",\"on\":\"#fff4e6\",\"track\":\"#eaded1\",\
                 \"fade\":900}",
            ),
        ];
        assert_eq!(looks.len(), PRESETS.len());
        for (name, json) in looks {
            let look = read(&fields(&format!("{{\"theme\": \"{name}\"}}"))).expect(name);
            assert_eq!(serde_json::to_string(&look).unwrap(), json, "{name}");
        }
    }

    #[test]
    fn a_stage_can_be_light() {
        let paper = "\"ground\": \"#ffffff\", \"card\": \"#f0f0f0\", \"text\": \"#000000\", \
                     \"accent\": \"#2563eb\", \"accent2\": \"#be185d\", \"voice2\": \"#7c3aed\"";
        let look = theme(&format!("{{{paper}, \"driver\": \"#0f766e\"}}")).expect("a light Stage");
        // The colours that Rust makes go the other way: the newest card and
        // the lines are darker than a card, and the softer words lighter
        // than the words. The ink on a plate is the light ground.
        assert_eq!(
            serde_json::to_string(&look).unwrap(),
            "{\"ground\":\"#ffffff\",\"card\":\"#f0f0f0\",\"cardNow\":\"#e2e2e2\",\
             \"line\":\"#cecece\",\"lineNow\":\"#bbbbbb\",\"text\":\"#000000\",\
             \"also\":\"#353535\",\"mid\":\"#565656\",\"soft\":\"#6a6a6a\",\
             \"accent\":\"#2563eb\",\"accent2\":\"#be185d\",\"voice2\":\"#7c3aed\",\
             \"driver\":\"#0f766e\",\"on\":\"#ffffff\",\"track\":\"#e6e6e6\",\"fade\":900}"
        );
        assert_eq!(FADE_LIGHT, 900);
        // With the Stage's own colour for the Driver it is not used: that
        // colour is light. So is each of the Stage's own on a light ground.
        assert_eq!(theme(&format!("{{{paper}}}")), None);
        assert_eq!(
            theme("{\"ground\": \"#ffffff\", \"card\": \"#f0f0f0\", \"text\": \"#000000\"}"),
            None
        );
        // Light is the side of the middle grey where black stands out more.
        assert!(Rgb(255, 255, 255).light() && !Rgb(0, 0, 0).light());
        assert!(rgb("#767676").light() && !rgb("#757575").light());
        assert!(
            rgb("#767676").contrast(Rgb(0, 0, 0)) > rgb("#767676").contrast(Rgb(255, 255, 255))
        );
        assert!(
            rgb("#757575").contrast(Rgb(0, 0, 0)) < rgb("#757575").contrast(Rgb(255, 255, 255))
        );
        assert!(!GROUND.light() && !CARD.light() && DRIVER.light());
        // A dark theme keeps the usual fade, and a grey one on the light
        // side of the middle takes the long one.
        let dark = theme("{\"ground\": \"#14101c\"}").expect("a dark Stage");
        assert_eq!(dark.fade, None);
        let grey = theme(
            "{\"ground\": \"#a0a0a0\", \"card\": \"#aaaaaa\", \"text\": \"#000000\", \
             \"accent\": \"#000060\", \"accent2\": \"#600000\", \"voice2\": \"#003000\", \
             \"driver\": \"#1b1b1b\"}",
        )
        .expect("a grey Stage");
        assert_eq!(grey.fade, Some(900));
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
            (
                "a Driver's colour like the ground",
                "{\"driver\": \"#0b1226\"}",
            ),
            (
                "a Driver's colour that the newest card hides",
                "{\"driver\": \"#6b6b6b\"}",
            ),
            // The Stage's own colour for the Driver is light: it does not
            // show on a light ground, with the Stage's accents or with
            // accents that fit.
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
            "{\"driver\": \"teal\"}",
            "{\"driver\": 0}",
            "{\"Driver\": \"#5eead4\"}",
            "{\"track\": \"#1a1a1a\"}",
            "{\"fade\": 900}",
            "{\"fade\": 0}",
            "{\"light\": true}",
        ] {
            assert_eq!(theme(json), None, "{json}");
        }
        assert_eq!(WORK_TEXT, 20..=32);
        // The line for the window: fixed, plain, with no path.
        assert!(NOT_USED.is_ascii() && NOT_USED.ends_with('.'));
        assert!(!NOT_USED.contains('\\') && !NOT_USED.contains('/') && !NOT_USED.contains('{'));
        assert!(NOT_USED.starts_with("The \"theme\" entry in broadcast.json was not used."));
        assert!(NOT_USED.ends_with("A light ground needs every colour."));
        assert!(!NOT_USED.contains("dark"));
        assert_eq!(KEYS.len(), 9);
        for key in KEYS {
            assert!(NOT_USED.contains(key), "{key}");
        }
    }

    /// The colour that shows for a part: the look's, or the Stage's own.
    fn shown(part: &Option<String>, own: Rgb) -> Rgb {
        part.as_deref().map_or(own, rgb)
    }

    /// The least contrast of a figure's bar to its track, in every look
    /// that passes.
    const BAR_MIN: f64 = 2.0;

    #[test]
    fn every_look_that_passes_can_be_read_from_what_the_page_gets() {
        let tones = [
            "#000000", "#091023", "#14101c", "#1b2430", "#3a3a3a", "#555555", "#6b6b6b", "#959595",
            "#c0c0c0", "#ffffff", "#ffb000", "#2ee6c9", "#7dffb2", "#f22f89", "#f4f1ea", "#0f766e",
        ];
        let some = |text: &str| Some(rgb(text));
        // Accents for a light ground, and for a dark one.
        let inks = [
            ["#2563eb", "#be185d", "#7c3aed", "#0f766e"],
            ["#000060", "#600000", "#003000", "#1b1b1b"],
            ["#ffb000", "#ff4d6d", "#7dffb2", "#5eead4"],
        ];
        let mut themes = vec![Given::default()];
        for a in tones {
            themes.push(Given {
                driver: some(a),
                ..Given::default()
            });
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
                themes.push(Given {
                    ground: some(a),
                    driver: some(b),
                    ..Given::default()
                });
                for c in tones {
                    themes.push(Given {
                        ground: some(a),
                        card: some(b),
                        text: some(c),
                        ..Given::default()
                    });
                    for ink in inks {
                        themes.push(Given {
                            ground: some(a),
                            card: some(b),
                            text: some(c),
                            accent: some(ink[0]),
                            accent2: some(ink[1]),
                            voice2: some(ink[2]),
                            driver: some(ink[3]),
                        });
                    }
                }
            }
        }
        let (mut passed, mut light) = (0, 0);
        let mut least_bar = f64::MAX;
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
                shown(&look.driver, DRIVER),
            ];
            // The page's own track is white at a tenth, on the ground.
            let track = shown(&look.track, rgb("#222839"));
            for bar in marks.into_iter().chain([text]) {
                least_bar = least_bar.min(bar.contrast(track));
                assert!(bar.contrast(track) >= BAR_MIN, "bar {given:?}");
            }
            // A light ground, and only that, takes the long fade. What
            // counts as light is worked out here from the luminance.
            let lum = (ground.contrast(Rgb(0, 0, 0)) * 0.05) - 0.05;
            let is_light = lum > (1.05_f64 * 0.05).sqrt() - 0.05;
            assert_eq!(look.fade, is_light.then_some(900), "fade {given:?}");
            light += usize::from(is_light);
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
        // Enough of them pass and enough do not, so the loop checks both,
        // and enough of those that pass are light.
        assert!(
            passed >= 100 && themes.len() - passed >= 1000 && light >= 100,
            "{passed} of {}, {light} light",
            themes.len()
        );
        // A bar and its track: the track is near the ground, so a bar that
        // stands out from the ground by 3 to 1 stands out from its track
        // by a little less.
        assert!(least_bar < MARK_MIN, "{least_bar}");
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
        // The Driver's colour, and the three places that read it.
        assert!(css.contains(&format!("--driver:var(--st-driver,{});", DRIVER.hex())));
        assert!(css.contains(".stage-card.r-driver{--role:var(--driver);}"));
        assert!(css.contains(".stage-plate.r-driver{--role:var(--driver);}"));
        assert!(css.contains(".stage.s-done{--state:var(--driver);}"));
        assert!(css.contains("--figure-3:var(--driver);"));
        assert_eq!(css.matches("var(--driver)").count(), 4);
        // A figure's track, and the Stage's fade.
        assert!(css.contains("--figure-track:var(--st-track,rgba(255,255,255,0.1));"));
        assert_eq!(
            GROUND.mix(Rgb(255, 255, 255), 0.1),
            GROUND.mix(TEXT, IN_TRACK)
        );
        assert!(css.contains("--fade:var(--st-fade,600ms);"));
        assert_eq!(css.matches("--fade:").count(), 1);
        assert_eq!(css.matches("var(--fade)").count(), 9);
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

    /// A rule of the Stage with each `var(--name, fallback)` taken out.
    fn bare(rule: &str) -> String {
        let mut out = String::new();
        let mut rest = rule;
        while let Some(at) = rest.find("var(--") {
            out.push_str(&rest[..at]);
            let mut depth = 0;
            let end = rest[at..]
                .char_indices()
                .find(|(_, c)| {
                    depth += i32::from(*c == '(') - i32::from(*c == ')');
                    depth == 0 && *c == ')'
                })
                .map_or(rest.len(), |(i, _)| at + i + 1);
            rest = &rest[end..];
        }
        out + rest
    }

    #[test]
    fn the_stage_has_no_colour_that_a_theme_cannot_reach() {
        assert_eq!(
            bare("a: var(--x, rgba(1, 2, 3, 0.1)) b var(--y)c"),
            "a:  b c"
        );
        assert_eq!(bare("color: #fff;"), "color: #fff;");
        // A fixed colour in a rule of the Stage would stay as it is on a
        // light ground. Each colour is a variable; a fixed one is only the
        // fallback of one.
        let mut rules = 0;
        for line in include_str!("../../ui/style.css").lines() {
            let line = line.trim_start();
            if !line.starts_with(".stage") {
                continue;
            }
            rules += 1;
            let bare = bare(line);
            assert!(!bare.contains('#'), "{line}");
            for word in ["rgb(", "rgba(", "hsl(", "hsla("] {
                assert!(!bare.contains(word), "{word} {line}");
            }
            let named = bare
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .any(|word| ["white", "black", "red", "grey", "gray"].contains(&word));
            assert!(!named, "{line}");
        }
        assert!(rules >= 150, "{rules}");
        // The fallbacks are the Stage's own dark look, so a light ground
        // is never half a theme: the check refuses it with any of them.
        for own in [TEXT, ACCENT, VOICE_2, DRIVER] {
            assert!(own.contrast(Rgb(255, 255, 255)) < MARK_MIN);
        }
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
            driver: Some(String::new()),
            on: Some(String::new()),
            track: Some(String::new()),
            work_text: Some(0),
            work_cell: Some(0),
            work_pulse: Some(0),
            fade: Some(0),
        };
        let json = serde_json::to_value(&full).unwrap();
        let parts = json.as_object().unwrap();
        assert_eq!(parts.len(), 19);
        assert!(js.contains(
            "varTHEME={ground:\"--st-ground\",card:\"--st-card\",cardNow:\"--st-card-now\",line:\"--st-line\",lineNow:\"--st-line-now\",text:\"--st-text\",also:\"--st-also\",mid:\"--st-mid\",soft:\"--st-soft\",accent:\"--st-accent\",accent2:\"--st-accent-2\",voice2:\"--st-voice-2\",driver:\"--st-driver\",on:\"--st-on\",track:\"--st-track\",};\
             varTHEME_PX={workText:\"--st-work-text\",workCell:\"--st-work-cell\",workPulse:\"--st-work-pulse\",};"
        ));
        assert!(js.contains("varTHEME_MS={fade:\"--st-fade\",};"));
        for part in parts.keys() {
            assert!(js.contains(&format!("{part}:\"--st-")), "{part}");
        }
        assert_eq!(js.matches("\"--st-").count(), 19);
        // The page checks each value again, and takes off what is not set.
        assert!(js.contains(
            "functionstageTheme(look){varroot=document.documentElement;\
             Object.keys(THEME).forEach(function(key){varvalue=look?look[key]:null;\
             if(typeofvalue===\"string\"&&/^#[0-9a-f]{6}$/.test(value))root.style.setProperty(THEME[key],value);\
             elseroot.style.removeProperty(THEME[key]);});\
             Object.keys(THEME_PX).forEach(function(key){varn=look?look[key]:null;\
             if(typeofn===\"number\"&&n>=20&&n<=40&&Math.floor(n)===n)root.style.setProperty(THEME_PX[key],n+\"px\");\
             elseroot.style.removeProperty(THEME_PX[key]);});\
             Object.keys(THEME_MS).forEach(function(key){varn=look?look[key]:null;\
             if(typeofn===\"number\"&&n>=600&&n<=2000&&Math.floor(n)===n)root.style.setProperty(THEME_MS[key],n+\"ms\");\
             elseroot.style.removeProperty(THEME_MS[key]);});}"
        ));
        // The page takes no fade under the stream's least, and Rust gives
        // only the long one.
        assert!((600..=2000).contains(&FADE_LIGHT));
        // Only while the Stage is down: at the start and when the mode
        // goes on, before the Stage hears of it. Never while it is on air.
        assert!(js.contains("if(!was)stageTheme(view.theme);"));
        assert_eq!(js.matches("stageTheme(").count(), 2);
        let at = |needle: &str| js.find(needle).unwrap_or_else(|| panic!("{needle}"));
        assert!(at("if(!was)stageTheme(view.theme);") < at("window.Stage.mode(broadcast.on);"));
        assert_eq!(js.matches("setProperty(").count(), 3);
        assert_eq!(js.matches("removeProperty(").count(), 3);
    }
}
