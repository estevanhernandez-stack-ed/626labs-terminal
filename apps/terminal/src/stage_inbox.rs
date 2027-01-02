//! The reader of the stage inbox: the drops of the stage hook
//! (`stage_hook.rs`) become cards for the page, as `stage` events.
//!
//! A drop is read only while broadcast mode is on. Each file is deleted before
//! its bytes are parsed. Nothing in it is trusted: every value is checked
//! again, the token must be its tab's, and the text passes the mask again. A
//! card holds no token and no session id: the id of a drop's session goes to
//! `reopen.rs` and to no page.
//!
//! The logic is in functions with their clocks passed in. [`start`] is the
//! thread around them.

use crate::broadcast::mask::Aliases;
use crate::broadcast::{stage_dir, Broadcast, MASK_LINE};
use crate::pty::Sessions;
use crate::stage_frame::Frame;
use crate::stage_hook::{self, Event, INBOX, MAX_DURATION_MS, MAX_INDEX};
use crate::stage_rail::{Rail, Shown};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use tauri::Manager;

/// How often the inbox is looked at.
const EVERY: Duration = Duration::from_millis(250);
/// The most files of one pass.
const PER_PASS: usize = 50;
/// The largest drop file that is read, in bytes.
const MAX_FILE: u64 = 64 * 1024;
/// A temp file younger than this is still being written.
const WRITING: Duration = Duration::from_secs(10);
/// The longest text of a card, in characters.
const MAX_CARD: usize = 2_000;
/// How long a missing batch of a message is waited for.
const GAP: Duration = Duration::from_millis(1_500);
/// A message with no batch for this long is forgotten.
const IDLE: Duration = Duration::from_secs(60);
/// The most messages tracked at once.
const MAX_MESSAGES: usize = 64;

/// One card for the page: a tab and what happened in it. It has no token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub tab: u32,
    #[serde(flatten)]
    pub event: Event,
}

/// What one pass gives: the cards, and whether a file or the folder could not
/// be handled.
#[derive(Debug, Default)]
pub struct Pass {
    pub cards: Vec<Card>,
    pub failed: bool,
    /// The sessions that reported: a tab and its session's id, each once.
    pub sessions: Vec<(u32, String)>,
}

/// A card's text with no Markdown marks: no `**`, `__` or backtick, a heading
/// with no `#`s, and no fence line. Line breaks stay.
pub fn plain(text: &str) -> String {
    text.split_inclusive('\n')
        .filter(|line| !is_fence(line))
        .map(|line| {
            unheaded(line)
                .replace("**", "")
                .replace("__", "")
                .replace('`', "")
        })
        .collect()
}

/// A line that opens or closes a code block: three backticks or more, then
/// nothing or one word.
fn is_fence(line: &str) -> bool {
    line.trim().strip_prefix("```").is_some_and(|rest| {
        let word = rest.trim_start_matches('`').trim();
        !word.contains('`') && !word.contains(char::is_whitespace)
    })
}

/// A heading line with its `#`s and the space taken off.
fn unheaded(line: &str) -> &str {
    let rest = line.trim_start_matches('#');
    match rest.strip_prefix(' ') {
        Some(title) if (1..=6).contains(&(line.len() - rest.len())) => title,
        _ => line,
    }
}

/// `text` cut to [`MAX_CARD`] characters.
fn cut(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MAX_CARD) {
        text.truncate(end);
    }
    text
}

/// What a card shows of a drop's text: masked, made plain, masked again and
/// cut. The second mask is for a name or a path that the Markdown marks split,
/// which the screen's rendering joins and so does [`plain`]. The cut comes
/// last, so it cannot leave the start of a name. A mask that panics gives the
/// fixed line, never the text.
fn card_text(text: &str, aliases: &Aliases, mask: &impl Fn(&str, &Aliases) -> String) -> String {
    catch_unwind(AssertUnwindSafe(|| {
        let first = mask(text, aliases);
        cut(mask(&plain(&first), aliases))
    }))
    .unwrap_or_else(|_| MASK_LINE.to_owned())
}

/// The card of one drop file's bytes, or none: not a drop, another version, a
/// wrong token, or a value the hook does not write. With the card comes the
/// id of the drop's session, when it has the shape that `claude` takes. The
/// id is not part of the card.
fn card_of(
    bytes: &[u8],
    check: &impl Fn(u32, &str) -> bool,
    aliases: &Aliases,
    mask: &impl Fn(&str, &Aliases) -> String,
) -> Option<(Card, Option<String>)> {
    let drop: stage_hook::Drop = serde_json::from_slice(bytes).ok()?;
    if drop.v != 1 || !check(drop.tab, &drop.token) {
        return None;
    }
    let session = drop.session.filter(|id| crate::resume::session_id_ok(id));
    let day = |ms: Option<u64>| ms.map(|ms| ms.min(MAX_DURATION_MS));
    let event = match drop.event {
        Event::Message {
            message_id,
            index,
            r#final,
            text,
        } => {
            if !stage_hook::uuid_shape(&message_id) || index > MAX_INDEX {
                return None;
            }
            Event::Message {
                message_id,
                index,
                r#final,
                text: card_text(&text, aliases, mask),
            }
        }
        Event::ToolStart { kind, tool_use_id } => Event::ToolStart {
            kind,
            tool_use_id: stage_hook::tool_id(tool_use_id),
        },
        Event::ToolEnd {
            kind,
            tool_use_id,
            duration_ms,
        } => Event::ToolEnd {
            kind,
            tool_use_id: stage_hook::tool_id(tool_use_id),
            duration_ms: day(duration_ms),
        },
        Event::ToolFailed {
            kind,
            tool_use_id,
            duration_ms,
        } => Event::ToolFailed {
            kind,
            tool_use_id: stage_hook::tool_id(tool_use_id),
            duration_ms: day(duration_ms),
        },
        Event::Stop => Event::Stop,
    };
    let card = Card {
        tab: drop.tab,
        event,
    };
    Some((card, session))
}

/// The time in a drop's name, `<tab>-<unix ms>-<more>`. None for a name of
/// another shape.
fn time_of(name: &str) -> Option<u128> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = name.splitn(3, '-');
    let (tab, ms, _) = (parts.next()?, parts.next()?, parts.next()?);
    if !digits(tab) || !digits(ms) {
        return None;
    }
    ms.parse().ok()
}

/// A temp file that the hook may still be writing. One with a time that cannot
/// be read, or a time ahead of `now`, counts as new.
fn still_written(path: &Path, found: &std::fs::Metadata, now: SystemTime) -> bool {
    path.extension().is_some_and(|e| e == "626tmp")
        && found
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_none_or(|age| age < WRITING)
}

/// The files of one pass: at most [`PER_PASS`], the oldest first by the time
/// in the name, then by name. A name of another shape comes last. A folder is
/// not a file and stays. The reader of the tab states uses it too
/// (`tab_state_inbox.rs`).
pub(crate) fn waiting(inbox: &Path, now: SystemTime) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(inbox)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() || still_written(&path, &meta, now) {
            continue;
        }
        let name = entry.file_name();
        let time = name.to_str().and_then(time_of);
        found.push(((time.is_none(), time, name), path));
    }
    found.sort();
    Ok(found
        .into_iter()
        .take(PER_PASS)
        .map(|(_, path)| path)
        .collect())
}

/// The bytes of a real `.json` file of at most [`MAX_FILE`] bytes. A link is
/// not followed.
fn read_whole(path: &Path) -> Option<Vec<u8>> {
    if path.extension()? != "json" {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut bytes = Vec::new();
    let file = options.open(path).ok()?;
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE).then_some(bytes)
}

/// Removes a file or a link. A link to a folder is removed as the link: what
/// it points at is not touched.
fn remove(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path).or_else(|e| match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::remove_dir(path),
        _ => Err(e),
    })
}

/// Reads a file and deletes it, whatever it holds. A file that cannot be
/// deleted gives no bytes, so it can never give two cards.
pub(crate) fn take(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let bytes = read_whole(path);
    remove(path)?;
    Ok(bytes)
}

/// One pass over the inbox. `check` says whether a token is its tab's, and
/// `mask` is the mask of broadcast mode.
pub fn pass(
    inbox: &Path,
    now: SystemTime,
    check: impl Fn(u32, &str) -> bool,
    aliases: &Aliases,
    mask: impl Fn(&str, &Aliases) -> String,
) -> Pass {
    let mut done = Pass::default();
    let Ok(files) = waiting(inbox, now) else {
        done.failed = true;
        return done;
    };
    for path in files {
        let Ok(bytes) = take(&path) else {
            done.failed = true;
            continue;
        };
        let Some(bytes) = bytes else {
            continue;
        };
        let Some((card, session)) = card_of(&bytes, &check, aliases, &mask) else {
            continue;
        };
        if let Some(session) = session.map(|id| (card.tab, id)) {
            if !done.sessions.contains(&session) {
                done.sessions.push(session);
            }
        }
        done.cards.push(card);
    }
    done
}

/// Deletes every file of the inbox and reads none: what is there is from
/// another moment. Folders stay. Nothing is made, and a linked folder on the
/// way is not followed.
pub fn clear(profile: Option<&Path>) {
    if let Some(inbox) = profile.and_then(|p| stage_dir::find(p, &INBOX)) {
        empty(&inbox);
    }
}

/// Deletes every file of `inbox` and reads none. Folders stay.
pub(crate) fn empty(inbox: &Path) {
    let Ok(entries) = std::fs::read_dir(inbox) else {
        say();
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let folder = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        if !folder && remove(&path).is_err() {
            say();
        }
    }
}

/// One log line for the run: no path and no text of a drop.
fn say() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::SeqCst) {
        eprintln!("stage: a part of the inbox could not be handled");
    }
}

/// A message whose batches are being put in order.
struct Message {
    tab: u32,
    id: String,
    /// The batch number wanted next.
    next: u32,
    /// The batches that came early, each with when it came.
    early: BTreeMap<u32, (Instant, Card)>,
    /// When the last batch came.
    last: Instant,
}

fn is_final(card: &Card) -> bool {
    matches!(card.event, Event::Message { r#final: true, .. })
}

impl Message {
    /// Releases everything that waits, in order. True when the final batch
    /// was in it.
    fn give_up(&mut self, out: &mut Vec<Card>) -> bool {
        let mut done = false;
        for (index, (_, card)) in std::mem::take(&mut self.early) {
            self.next = index + 1;
            done |= is_final(&card);
            out.push(card);
        }
        done
    }
}

/// Puts each message's batches in order: hooks run on their own, so a later
/// batch can land first. Every other card passes at once.
#[derive(Default)]
pub struct Order {
    /// The oldest first.
    open: Vec<Message>,
}

impl Order {
    /// Takes in the new cards and gives the ones to show now. A batch that has
    /// waited [`GAP`] for the ones before it is released with all that wait
    /// behind it.
    pub fn step(&mut self, cards: Vec<Card>, now: Instant) -> Vec<Card> {
        let mut out = Vec::new();
        for card in cards {
            self.take_in(card, now, &mut out);
        }
        self.open.retain_mut(|message| {
            let late = message
                .early
                .values()
                .any(|(since, _)| now.saturating_duration_since(*since) >= GAP);
            if late && message.give_up(&mut out) {
                return false;
            }
            now.saturating_duration_since(message.last) < IDLE
        });
        out
    }

    fn take_in(&mut self, card: Card, now: Instant, out: &mut Vec<Card>) {
        let Event::Message {
            message_id, index, ..
        } = &card.event
        else {
            out.push(card);
            return;
        };
        let (tab, id, index) = (card.tab, message_id.clone(), *index);
        let found = self.open.iter().position(|m| m.tab == tab && m.id == id);
        let at = found.unwrap_or_else(|| {
            if self.open.len() >= MAX_MESSAGES {
                self.open.remove(0).give_up(out);
            }
            self.open.push(Message {
                tab,
                id,
                next: 0,
                early: BTreeMap::new(),
                last: now,
            });
            self.open.len() - 1
        });
        let message = &mut self.open[at];
        message.last = now;
        // Given up on already, or shown: not out of order.
        if index < message.next {
            return;
        }
        message.early.entry(index).or_insert((now, card));
        let mut done = false;
        while let Some((_, card)) = message.early.remove(&message.next) {
            message.next += 1;
            done |= is_final(&card);
            out.push(card);
        }
        if done {
            self.open.remove(at);
        }
    }
}

/// What the app keeps for the Stage: the order of the batches, the limit of
/// the work rail (`stage_rail.rs`) and the state frame (`stage_frame.rs`).
/// The first lock holds a pass and a clear apart.
#[derive(Default)]
pub struct Inbox(Mutex<Order>, Mutex<Rail>, Frame);

impl Inbox {
    fn order(&self) -> MutexGuard<'_, Order> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rail(&self) -> MutexGuard<'_, Rail> {
        self.1.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the page gets of one look's cards: a tab's tool calls that start
    /// too close together are counted, not sent one by one.
    pub fn limited(&self, cards: Vec<Card>, at: Instant) -> Vec<Shown> {
        self.rail().step(cards, at)
    }

    /// The state frame: the page's reports go in, and the loop asks it for
    /// the word.
    pub fn frame(&self) -> &Frame {
        &self.2
    }

    /// One look of the loop. Off air it reads nothing.
    pub fn tick(
        &self,
        profile: Option<&Path>,
        mode: &Broadcast,
        check: impl Fn(u32, &str) -> bool,
        mask: impl Fn(&str, &Aliases) -> String,
        now: SystemTime,
        at: Instant,
    ) -> Pass {
        let mut order = self.order();
        if !mode.is_on() {
            return Pass::default();
        }
        catch_unwind(AssertUnwindSafe(|| {
            let inbox = profile.and_then(|p| stage_dir::find(p, &INBOX));
            let mut done = inbox.map_or_else(Pass::default, |inbox| {
                pass(&inbox, now, check, &mode.aliases(), mask)
            });
            done.cards = order.step(done.cards, at);
            done
        }))
        .unwrap_or_else(|_| Pass {
            failed: true,
            ..Pass::default()
        })
    }

    /// After a switch of the mode, in either direction: the drops and the
    /// held batches are from another moment.
    pub fn switched(&self, profile: Option<&Path>, was_on: bool, on: bool) {
        self.2.switched(was_on, on);
        if was_on != on {
            let mut order = self.order();
            *order = Order::default();
            *self.rail() = Rail::default();
            clear(profile);
        }
    }
}

/// At app start: clears the inbox, then looks at it every [`EVERY`] on a
/// thread that ends with the app.
pub fn start(app: tauri::AppHandle) {
    let profile = crate::profile_folder();
    clear(profile.as_deref());
    std::thread::spawn(move || loop {
        std::thread::sleep(EVERY);
        let at = Instant::now();
        let done = app.state::<Inbox>().tick(
            profile.as_deref(),
            &app.state::<Broadcast>(),
            |tab, token| app.state::<Sessions>().stage.tokens.check(tab, token),
            stage_hook::masked,
            SystemTime::now(),
            at,
        );
        if done.failed {
            say();
        }
        // The session of a tab, for that tab's next start (`reopen.rs`).
        crate::note_sessions(&app, &done.sessions);
        let inbox = app.state::<Inbox>();
        let mut shown = inbox.limited(done.cards, at);
        let on = app.state::<Broadcast>().is_on();
        let words = inbox.frame().tick(on, crate::approval::now_ms());
        shown.extend(words.into_iter().map(Shown::Frame));
        // Each event goes to the window of its tab, and to no other.
        for shown in &shown {
            crate::windows::emit_tab(&app, shown.tab(), "stage", shown);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::mask::{dots, Alias};
    use crate::stage::Tokens;
    use crate::stage_hook::{drop_for, masked, write_drop, ToolKind};

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626-stage-inbox-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A profile folder with its inbox.
    fn made(tag: &str) -> (PathBuf, PathBuf) {
        let profile = temp(tag);
        let inbox = stage_dir::make(&profile, &INBOX).unwrap();
        (profile, inbox)
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn run(inbox: &Path, tokens: &Tokens, aliases: &Aliases) -> Vec<Card> {
        let done = pass(
            inbox,
            SystemTime::now(),
            |tab, token| tokens.check(tab, token),
            aliases,
            masked,
        );
        assert!(!done.failed);
        done.cards
    }

    fn shown(card: &Card) -> String {
        serde_json::to_string(card).unwrap()
    }

    /// A drop as a file holds it, written by hand: `rest` follows the token.
    fn hand(token: &str, rest: &str) -> String {
        format!(r#"{{"v":1,"tab":7,"token":"{token}",{rest}}}"#)
    }

    fn message_rest(index: u32, last: bool, text: &str) -> String {
        format!(
            r#""event":"message","messageId":"{ID}","index":{index},"final":{last},"text":{}"#,
            serde_json::to_string(text).unwrap()
        )
    }

    fn put(inbox: &Path, ms: u64, body: &str) {
        std::fs::write(inbox.join(format!("7-{ms}-00000000.json")), body).unwrap();
    }

    fn text_of(card: &Card) -> &str {
        match &card.event {
            Event::Message { text, .. } => text,
            other => panic!("{other:?}"),
        }
    }

    /// The card of one hand-written message drop, with its real token.
    fn card_for(tag: &str, text: &str, aliases: &Aliases) -> Card {
        let (profile, inbox) = made(tag);
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        put(&inbox, 1, &hand(&token, &message_rest(0, false, text)));
        let mut cards = run(&inbox, &tokens, aliases);
        let _ = std::fs::remove_dir_all(&profile);
        assert_eq!(cards.len(), 1);
        cards.remove(0)
    }

    fn host() -> Aliases {
        Aliases::new(vec![Alias {
            name: "Example Person".to_owned(),
            show: Some("Host".to_owned()),
        }])
    }

    /// From the hook's input to the card's JSON, through the hook's own drop
    /// and write.
    #[test]
    fn a_drop_of_each_event_becomes_its_card_and_the_file_is_deleted() {
        let (profile, inbox) = made("each");
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        let tool = r#""tool_name":"Bash","tool_use_id":"toolu_01""#;
        let inputs = [
            format!(
                r#"{{"hook_event_name":"MessageDisplay","message_id":"{ID}","index":0,"delta":"Hi.\n"}}"#
            ),
            format!(r#"{{"hook_event_name":"PreToolUse",{tool}}}"#),
            format!(r#"{{"hook_event_name":"PostToolUse",{tool},"duration_ms":12}}"#),
            format!(r#"{{"hook_event_name":"PostToolUseFailure",{tool}}}"#),
            r#"{"hook_event_name":"Stop"}"#.to_owned(),
        ];
        for (ms, input) in inputs.iter().enumerate() {
            let drop = drop_for(input.as_bytes(), 7, &token, &Aliases::none()).unwrap();
            write_drop(&inbox, &drop, ms as u128, [0; 4]).unwrap();
        }
        let cards: Vec<String> = run(&inbox, &tokens, &Aliases::none())
            .iter()
            .map(shown)
            .collect();
        let want = [
            format!(
                r#"{{"tab":7,"event":"message","messageId":"{ID}","index":0,"final":false,"text":"Hi.\n"}}"#
            ),
            r#"{"tab":7,"event":"toolStart","kind":"run","toolUseId":"toolu_01"}"#.to_owned(),
            r#"{"tab":7,"event":"toolEnd","kind":"run","toolUseId":"toolu_01","durationMs":12}"#
                .to_owned(),
            r#"{"tab":7,"event":"toolFailed","kind":"run","toolUseId":"toolu_01"}"#.to_owned(),
            r#"{"tab":7,"event":"stop"}"#.to_owned(),
        ];
        assert_eq!(cards, want);
        assert!(names(&inbox).is_empty());
        for card in &cards {
            assert!(!card.contains("token") && !card.contains(&token), "{card}");
        }
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// The file is gone before anything looks at what it holds.
    #[test]
    fn a_file_is_deleted_before_its_drop_is_checked() {
        let (profile, inbox) = made("gone-first");
        put(&inbox, 1, &hand("made-up", r#""event":"stop""#));
        let done = pass(
            &inbox,
            SystemTime::now(),
            |_, _| names(&inbox).is_empty(),
            &Aliases::none(),
            masked,
        );
        assert_eq!(done.cards.len(), 1);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_bad_drop_gives_no_card_and_its_file_is_gone() {
        let (profile, inbox) = made("bad");
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        let stop = r#""event":"stop""#;
        let good = hand(&token, stop);
        let id = |id: &str| message_rest(0, false, "x").replace(ID, id);
        let cases = [
            "not json".to_owned(),
            String::new(),
            "{}".to_owned(),
            // Over the cap by one byte, and still a good drop to a parser.
            format!("{good}{}", " ".repeat(MAX_FILE as usize + 1 - good.len())),
            good.replace(r#""v":1"#, r#""v":2"#),
            good.replace(r#""v":1,"#, ""),
            hand(&"0".repeat(64), stop),
            hand("", stop),
            // A tab with no token.
            good.replace(r#""tab":7"#, r#""tab":8"#),
            hand(&token, &id("../../made-up")),
            hand(&token, &message_rest(MAX_INDEX + 1, false, "x")),
            hand(&token, r#""event":"other""#),
            hand(&token, r#""event":"toolStart","kind":"made-up""#),
        ];
        for (ms, body) in cases.iter().enumerate() {
            put(&inbox, ms as u64, body);
        }
        // Good drops under names that are not read.
        std::fs::write(inbox.join("7-90-00000000.txt"), &good).unwrap();
        std::fs::write(inbox.join("loose"), &good).unwrap();
        let folder = inbox.join("7-91-00000000.json");
        std::fs::create_dir(&folder).unwrap();
        assert!(run(&inbox, &tokens, &Aliases::none()).is_empty());
        assert_eq!(names(&inbox), ["7-91-00000000.json"]);
        assert!(folder.is_dir());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_file_of_the_largest_size_is_read() {
        let (profile, inbox) = made("at-cap");
        let tokens = Tokens::default();
        let good = hand(&tokens.issue(7), r#""event":"stop""#);
        let padded = format!("{good}{}", " ".repeat(MAX_FILE as usize - good.len()));
        assert_eq!(padded.len() as u64, MAX_FILE);
        put(&inbox, 1, &padded);
        assert_eq!(run(&inbox, &tokens, &Aliases::none()).len(), 1);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_value_the_hook_does_not_write_is_held_to_its_limit() {
        let (profile, inbox) = made("limits");
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        put(
            &inbox,
            1,
            &hand(
                &token,
                r#""event":"toolEnd","kind":"read","toolUseId":"a/b","durationMs":86400001"#,
            ),
        );
        put(
            &inbox,
            2,
            &hand(
                &token,
                &format!(
                    r#""event":"toolStart","kind":"web","toolUseId":"{}""#,
                    "x".repeat(81)
                ),
            ),
        );
        let cards: Vec<String> = run(&inbox, &tokens, &Aliases::none())
            .iter()
            .map(shown)
            .collect();
        assert_eq!(
            cards,
            [
                r#"{"tab":7,"event":"toolEnd","kind":"read","durationMs":86400000}"#,
                r#"{"tab":7,"event":"toolStart","kind":"web"}"#,
            ]
        );
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_young_temp_file_stays_and_an_old_one_goes() {
        let (profile, inbox) = made("temp-file");
        let tokens = Tokens::default();
        let good = hand(&tokens.issue(7), r#""event":"stop""#);
        std::fs::write(inbox.join("7-1-00000000.626tmp"), &good).unwrap();
        let at = |now: SystemTime| {
            pass(&inbox, now, |_, _| true, &Aliases::none(), masked)
                .cards
                .len()
        };
        assert_eq!(at(SystemTime::now()), 0);
        // A clock that is behind the file's time leaves it too.
        assert_eq!(at(SystemTime::now() - Duration::from_secs(60)), 0);
        assert_eq!(names(&inbox), ["7-1-00000000.626tmp"]);
        assert_eq!(at(SystemTime::now() + WRITING + Duration::from_secs(1)), 0);
        assert!(names(&inbox).is_empty());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_pass_takes_the_fifty_oldest_the_oldest_first() {
        let (profile, inbox) = made("fifty");
        let tokens = Tokens::default();
        // Each tab's number falls as the time rises, so the order of the
        // names is not the order of the times.
        for ms in 0..=PER_PASS as u64 {
            let tab = 100 - ms as u32;
            let token = tokens.issue(tab);
            std::fs::write(
                inbox.join(format!("{tab}-{ms}-00000000.json")),
                format!(r#"{{"v":1,"tab":{tab},"token":"{token}","event":"stop"}}"#),
            )
            .unwrap();
        }
        let tabs: Vec<u32> = run(&inbox, &tokens, &Aliases::none())
            .iter()
            .map(|c| c.tab)
            .collect();
        assert_eq!(tabs, (51..=100).rev().collect::<Vec<u32>>());
        assert_eq!(names(&inbox), ["50-50-00000000.json"]);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_name_of_another_shape_comes_last() {
        assert_eq!(
            time_of("7-1767000000000-001abcff.json"),
            Some(1_767_000_000_000)
        );
        for other in ["", "a.json", "7-5.json", "x-5-a.json", "7-x-a.json", "7--a"] {
            assert_eq!(time_of(other), None, "{other}");
        }
        let (profile, inbox) = made("shape");
        for name in ["0.json", "7-9-b.json", "7-10-a.json", "7-9-a.json"] {
            std::fs::write(inbox.join(name), b"x").unwrap();
        }
        let order: Vec<String> = waiting(&inbox, SystemTime::now())
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(order, ["7-9-a.json", "7-9-b.json", "7-10-a.json", "0.json"]);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_text_that_was_not_masked_on_disk_is_masked_for_the_card() {
        let delta = "Example Person, see C:\\Users\\example\\notes.txt\nnow";
        let card = card_for("second-mask", delta, &host());
        assert_eq!(text_of(&card), masked(delta, &host()), "{}", shown(&card));
        assert!(text_of(&card).starts_with("Host"));
        let json = shown(&card);
        assert!(!json.contains("Person") && !json.contains("Users") && !json.contains("notes"));
    }

    /// The marks hide the name from the first mask, and `plain` would join it.
    #[test]
    fn a_name_split_by_markdown_marks_does_not_reach_the_card() {
        for (tag, split) in [
            ("bold", "**Example** Person here"),
            ("ticks", "Exam`ple` Person here"),
        ] {
            let card = card_for(tag, split, &host());
            assert!(text_of(&card).starts_with("Host"), "{}", shown(&card));
            assert!(!text_of(&card).contains("Example"), "{}", shown(&card));
        }
        // And the cut comes after it: no start of the name is left at the end.
        let long = format!("{}Exam**ple** Person", "a ".repeat((MAX_CARD - 6) / 2));
        let card = card_for("cut-name", &long, &host());
        assert!(text_of(&card).chars().count() <= MAX_CARD);
        assert!(!text_of(&card).contains("Exa"), "{}", text_of(&card));
    }

    #[test]
    fn a_mask_that_panics_gives_the_mask_line_never_the_text() {
        let (profile, inbox) = made("panic");
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        put(
            &inbox,
            1,
            &hand(&token, &message_rest(0, true, "made-up words")),
        );
        let done = pass(
            &inbox,
            SystemTime::now(),
            |tab, token| tokens.check(tab, token),
            &Aliases::none(),
            |_: &str, _: &Aliases| -> String { panic!("a broken mask") },
        );
        assert_eq!(done.cards.len(), 1);
        assert_eq!(text_of(&done.cards[0]), MASK_LINE);
        assert!(!shown(&done.cards[0]).contains("made-up"));
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn plain_takes_the_marks_off_and_nothing_else() {
        for (given, want) in [
            ("a **bold** word", "a bold word"),
            ("a __strong__ word", "a strong word"),
            ("run `cargo test` now", "run cargo test now"),
            ("# One\n## Two\n###### Six\n", "One\nTwo\nSix\n"),
            ("####### seven", "####### seven"),
            ("#tag and C# and # in a line", "#tag and C# and # in a line"),
            ("```\ncode\n```\nafter", "code\nafter"),
            ("```rust\nlet a;\n  ```  \n", "let a;\n"),
            ("````c++\r\nx\r\n````\r\n", "x\r\n"),
            ("``` one two\n", " one two\n"),
            ("```a``` b\n", "a b\n"),
            ("one\n\ntwo\r\n", "one\n\ntwo\r\n"),
            (
                "*one* _two_ - three > [four](five)",
                "*one* _two_ - three > [four](five)",
            ),
            ("", ""),
        ] {
            assert_eq!(plain(given), want, "{given:?}");
        }
    }

    #[test]
    fn plain_leaves_a_masked_run_of_dots() {
        let line = format!("see {} and {}\n", dots(12), dots(3));
        assert_eq!(plain(&line), line);
    }

    #[test]
    fn a_card_s_text_is_cut_at_2000_characters() {
        let long = "\u{20ac}".repeat(MAX_CARD + 5);
        assert_eq!(cut(long).chars().count(), MAX_CARD);
        let exact = "a".repeat(MAX_CARD);
        assert_eq!(cut(exact.clone()), exact);
        let card = card_for("long", &"a ".repeat(MAX_CARD), &Aliases::none());
        assert_eq!(text_of(&card).chars().count(), MAX_CARD);
    }

    fn batch(tab: u32, id: &str, index: u32, last: bool) -> Card {
        Card {
            tab,
            event: Event::Message {
                message_id: id.to_owned(),
                index,
                r#final: last,
                text: String::new(),
            },
        }
    }

    fn part(index: u32) -> Card {
        batch(7, ID, index, false)
    }

    fn indexes(cards: &[Card]) -> Vec<u32> {
        cards
            .iter()
            .map(|c| match &c.event {
                Event::Message { index, .. } => *index,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn batches_in_order_pass_at_once() {
        let (mut order, t) = (Order::default(), Instant::now());
        for i in 0..3 {
            assert_eq!(indexes(&order.step(vec![part(i)], t)), [i]);
        }
    }

    #[test]
    fn batches_out_of_order_are_put_right() {
        let (mut order, t) = (Order::default(), Instant::now());
        assert!(order.step(vec![part(2)], t).is_empty());
        assert_eq!(indexes(&order.step(vec![part(0)], after(t, 100))), [0]);
        assert_eq!(indexes(&order.step(vec![part(1)], after(t, 200))), [1, 2]);
        let mut order = Order::default();
        let out = order.step(vec![part(2), part(0), part(1)], t);
        assert_eq!(indexes(&out), [0, 1, 2]);
    }

    #[test]
    fn a_gap_is_given_up_after_1500_ms() {
        let (mut order, t) = (Order::default(), Instant::now());
        assert!(order.step(vec![part(3), part(1)], t).is_empty());
        assert!(order.step(Vec::new(), after(t, 1_499)).is_empty());
        assert_eq!(indexes(&order.step(Vec::new(), after(t, 1_500))), [1, 3]);
        // It goes on from there, and a batch given up on is not shown late.
        assert!(order.step(vec![part(2)], after(t, 1_600)).is_empty());
        assert_eq!(indexes(&order.step(vec![part(4)], after(t, 1_700))), [4]);
        assert!(order.step(Vec::new(), after(t, 9_000)).is_empty());
    }

    /// A batch that fills the gap as the time runs out is used.
    #[test]
    fn a_batch_that_comes_as_the_gap_ends_fills_it() {
        let (mut order, t) = (Order::default(), Instant::now());
        assert!(order.step(vec![part(1)], t).is_empty());
        assert_eq!(indexes(&order.step(vec![part(0)], after(t, 1_500))), [0, 1]);
    }

    #[test]
    fn a_batch_that_comes_twice_is_shown_once() {
        let (mut order, t) = (Order::default(), Instant::now());
        assert_eq!(indexes(&order.step(vec![part(0), part(0)], t)), [0]);
        assert_eq!(
            indexes(&order.step(vec![part(2), part(2), part(1)], t)),
            [1, 2]
        );
    }

    #[test]
    fn a_final_batch_or_a_minute_forgets_the_message() {
        let (mut order, t) = (Order::default(), Instant::now());
        order.step(vec![batch(7, ID, 1, true)], t);
        assert_eq!(order.open.len(), 1);
        assert_eq!(indexes(&order.step(vec![part(0)], t)), [0, 1]);
        assert!(order.open.is_empty());
        // Released by the gap, the final forgets it too.
        order.step(vec![batch(7, ID, 1, true)], t);
        assert_eq!(indexes(&order.step(Vec::new(), after(t, 1_500))), [1]);
        assert!(order.open.is_empty());
        order.step(vec![part(0)], t);
        order.step(Vec::new(), after(t, 59_999));
        assert_eq!(order.open.len(), 1);
        order.step(Vec::new(), after(t, 60_000));
        assert!(order.open.is_empty());
    }

    #[test]
    fn each_tab_and_message_has_its_own_order_and_other_cards_pass() {
        let (mut order, t) = (Order::default(), Instant::now());
        let stop = Card {
            tab: 7,
            event: Event::Stop,
        };
        let tool = Card {
            tab: 7,
            event: Event::ToolStart {
                kind: ToolKind::Run,
                tool_use_id: None,
            },
        };
        let other = "1f8fad5b-d9cb-469f-a165-70867728950e";
        let out = order.step(
            vec![
                part(1),
                stop.clone(),
                batch(8, ID, 0, false),
                tool.clone(),
                batch(7, other, 0, false),
            ],
            t,
        );
        assert_eq!(
            out,
            [
                stop,
                batch(8, ID, 0, false),
                tool,
                batch(7, other, 0, false)
            ]
        );
    }

    #[test]
    fn at_most_64_messages_are_tracked_and_the_oldest_goes_first() {
        let (mut order, t) = (Order::default(), Instant::now());
        for tab in 0..MAX_MESSAGES as u32 {
            assert!(order.step(vec![batch(tab, ID, 1, false)], t).is_empty());
        }
        assert_eq!(order.open.len(), MAX_MESSAGES);
        // One more: the first is let go, with what it held.
        let out = order.step(vec![batch(1_000, ID, 1, false)], t);
        assert_eq!(out, [batch(0, ID, 1, false)]);
        assert_eq!(order.open.len(), MAX_MESSAGES);
        assert_eq!(order.open[0].tab, 1);
    }

    #[test]
    fn a_clear_deletes_every_file_and_keeps_the_folders() {
        let (profile, inbox) = made("clear");
        for name in ["7-1-a.json", "7-2-b.626tmp", "loose"] {
            std::fs::write(inbox.join(name), b"x").unwrap();
        }
        std::fs::create_dir(inbox.join("kept.json")).unwrap();
        clear(Some(&profile));
        assert_eq!(names(&inbox), ["kept.json"]);
        let _ = std::fs::remove_dir_all(&profile);
        // With no inbox nothing is made.
        let empty = temp("clear-none");
        clear(Some(&empty));
        clear(None);
        assert!(names(&empty).is_empty());
        let _ = std::fs::remove_dir_all(&empty);
    }

    /// Unix only: to make a link on Windows takes a right that a test run
    /// does not have, or a program.
    #[cfg(unix)]
    #[test]
    fn a_linked_inbox_is_not_followed() {
        let profile = temp("linked");
        let elsewhere = temp("linked-to");
        std::fs::write(elsewhere.join("keep.json"), b"x").unwrap();
        stage_dir::make(&profile, &INBOX[..3]).unwrap();
        let link = INBOX.iter().fold(profile.clone(), |p, part| p.join(part));
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        clear(Some(&profile));
        let mode = Broadcast::default();
        mode.set_on(true);
        tick(&Inbox::default(), &profile, &mode, Instant::now());
        assert_eq!(names(&elsewhere), ["keep.json"]);
        let _ = std::fs::remove_dir_all(&profile);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    fn tick(inbox: &Inbox, profile: &Path, mode: &Broadcast, at: Instant) -> Vec<Card> {
        inbox
            .tick(
                Some(profile),
                mode,
                |_, _| true,
                masked,
                SystemTime::now(),
                at,
            )
            .cards
    }

    #[test]
    fn off_air_the_look_reads_and_deletes_nothing() {
        let (profile, inbox) = made("off-air");
        put(&inbox, 1, &hand("made-up", r#""event":"stop""#));
        let (kept, mode) = (Inbox::default(), Broadcast::default());
        assert!(tick(&kept, &profile, &mode, Instant::now()).is_empty());
        assert_eq!(names(&inbox).len(), 1);
        mode.set_on(true);
        assert_eq!(tick(&kept, &profile, &mode, Instant::now()).len(), 1);
        assert!(names(&inbox).is_empty());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn a_switch_either_way_clears_the_drops_and_the_held_batches() {
        let (profile, inbox) = made("switch");
        let (kept, mode, t) = (Inbox::default(), Broadcast::default(), Instant::now());
        mode.set_on(true);
        for (was_on, on) in [(true, false), (false, true)] {
            put(&inbox, 1, &hand("made-up", &message_rest(1, false, "x")));
            assert!(tick(&kept, &profile, &mode, t).is_empty());
            put(&inbox, 2, &hand("made-up", r#""event":"stop""#));
            // No change of the mode, no clear.
            kept.switched(Some(&profile), was_on, was_on);
            assert_eq!(names(&inbox).len(), 1);
            kept.switched(Some(&profile), was_on, on);
            assert!(names(&inbox).is_empty());
            assert!(tick(&kept, &profile, &mode, after(t, 5_000)).is_empty());
        }
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// A switch of the mode also starts the work rail's count again.
    #[test]
    fn a_switch_starts_the_rail_s_limit_again() {
        let (kept, t) = (Inbox::default(), Instant::now());
        let call = || Card {
            tab: 7,
            event: Event::ToolStart {
                kind: stage_hook::ToolKind::Run,
                tool_use_id: None,
            },
        };
        let out = kept.limited(vec![call(), call()], t);
        assert!(matches!(out[..], [Shown::Card(_), Shown::More(_)]));
        // No change of the mode: the count goes on.
        kept.switched(None, false, false);
        assert!(matches!(
            kept.limited(vec![call()], t)[..],
            [Shown::More(_)]
        ));
        kept.switched(None, false, true);
        assert!(matches!(
            kept.limited(vec![call()], t)[..],
            [Shown::Card(_)]
        ));
    }

    /// A switch of the mode also starts the state frame again, and the
    /// page's report is its one way in.
    #[test]
    fn a_switch_starts_the_state_frame_again() {
        use crate::stage_frame::{Front, Word};
        let kept = Inbox::default();
        let front = Front {
            tab: Some(7),
            working: true,
            asks: false,
            rings: 0,
            seen_rings: 0,
        };
        let states =
            |list: Vec<crate::stage_frame::Said>| list.iter().map(|s| s.state).collect::<Vec<_>>();
        kept.frame().report(true, "main", front, 1_000);
        assert_eq!(states(kept.frame().tick(true, 1_000)), vec![Word::Working]);
        // No change of the mode: the word is kept, so it is not said again.
        kept.switched(None, true, true);
        assert_eq!(kept.frame().tick(true, 9_000), Vec::new());
        kept.switched(None, true, false);
        kept.switched(None, false, true);
        assert_eq!(kept.frame().tick(true, 9_500), Vec::new());
        kept.frame().report(true, "main", front, 9_600);
        assert_eq!(states(kept.frame().tick(true, 9_600)), vec![Word::Working]);
        // The report names the window that sent it, by the framework's
        // label, and a window that is gone takes its frame with it.
        let main = code(include_str!("main.rs"));
        assert_eq!(
            main.matches(
                "inbox.frame().report(mode.is_on(),window.label(),seen,approval::now_ms());"
            )
            .count(),
            1
        );
        assert_eq!(
            main.matches("app.state::<stage_inbox::Inbox>().frame().gone(window.label());")
                .count(),
            1
        );
        assert_eq!(main.matches(".frame()").count(), 2);
        assert_eq!(here().matches(".frame().tick(").count(), 1);
        assert!(here().contains("self.2.switched(was_on,on);"));
    }

    /// The code of a file, with no comments, no tests and no spaces.
    fn code(source: &str) -> String {
        let source = source.split("mod tests {").next().unwrap_or(source);
        source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect()
    }

    fn here() -> String {
        code(include_str!("stage_inbox.rs"))
    }

    #[test]
    fn a_look_off_air_returns_before_any_file() {
        let here = here();
        let gate = "letmutorder=self.order();if!mode.is_on(){returnPass::default();}";
        assert_eq!(here.matches(gate).count(), 1);
        let tick = &here[here.find("pubfntick(").unwrap()..];
        assert!(tick.find(gate).unwrap() < tick.find("stage_dir::find(").unwrap());
        // The thread does no file work of its own: its one look is `tick`.
        // The other `tick` is the state frame's, which has no file.
        let start = &here[here.find("pubfnstart(").unwrap()..];
        assert_eq!(start.matches(".tick(").count(), 2);
        assert_eq!(start.matches(".frame().tick(").count(), 1);
        assert_eq!(start.matches("clear(").count(), 1);
        for no in ["pass(", "read_", "read(", "std::fs"] {
            assert!(!start.contains(no), "{no}");
        }
    }

    #[test]
    fn a_drops_session_goes_with_its_tab_and_never_into_a_card() {
        const SESSION: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
        let (profile, inbox) = made("session");
        let tokens = Tokens::default();
        let token = tokens.issue(7);
        let other = tokens.issue(8);
        let with = |session: &str, rest: &str| {
            format!(r#"{{"v":1,"tab":7,"token":"{token}","session":"{session}",{rest}}}"#)
        };
        let stop = r#""event":"stop""#;
        // Two drops of one session, and one with no id.
        put(
            &inbox,
            1,
            &with(SESSION, &message_rest(0, false, "Hello.\n")),
        );
        put(&inbox, 2, &with(SESSION, stop));
        put(&inbox, 3, &hand(&token, stop));
        // Not taken: a token of another tab, a wrong token, another
        // version, an id of another shape, and an event that is none.
        put(&inbox, 4, &with(SESSION, stop).replace(&token, &other));
        put(&inbox, 5, &with(SESSION, stop).replace(&token, "0000"));
        put(
            &inbox,
            6,
            &with(SESSION, stop).replace(r#""v":1"#, r#""v":2"#),
        );
        put(
            &inbox,
            7,
            &with("7C9E6679-7425-40DE-944B-E07FC1F90AE7", stop),
        );
        put(&inbox, 8, &with("latest; calc", stop));
        put(&inbox, 9, &with(SESSION, r#""event":"nothing""#));
        let done = pass(
            &inbox,
            SystemTime::now(),
            |tab, token| tokens.check(tab, token),
            &Aliases::none(),
            masked,
        );
        assert!(!done.failed);
        // The session once, with the tab whose token the drop had.
        assert_eq!(done.sessions, vec![(7, SESSION.to_owned())]);
        // The cards: the three good drops and the two whose id had another
        // shape. No card holds an id.
        assert_eq!(done.cards.len(), 5);
        for card in &done.cards {
            let sent = shown(card);
            assert!(
                !sent.contains("session") && !sent.contains(SESSION),
                "{sent}"
            );
        }
        let _ = std::fs::remove_dir_all(&profile);
        // The id leaves `card_of` beside the card, and the pass gives it to
        // `Pass.sessions` and to nothing else.
        let here = here();
        assert!(
            here.contains("letsession=drop.session.filter(|id|crate::resume::session_id_ok(id));")
        );
        assert!(here.contains("letcard=Card{tab:drop.tab,event,};Some((card,session))}"));
        assert!(here.contains(
            "letSome((card,session))=card_of(&bytes,&check,aliases,&mask)else{continue;};\
             ifletSome(session)=session.map(|id|(card.tab,id)){\
             if!done.sessions.contains(&session){done.sessions.push(session);}}\
             done.cards.push(card);"
        ));
        assert_eq!(here.matches("done.sessions").count(), 3);
        assert_eq!(here.matches("drop.session").count(), 1);
    }

    #[test]
    fn a_file_is_taken_off_the_disk_before_it_is_parsed() {
        let here = here();
        assert!(here.contains(
            "fntake(path:&Path)->std::io::Result<Option<Vec<u8>>>{letbytes=read_whole(path);remove(path)?;Ok(bytes)}"
        ));
        // The definition and that one call.
        assert_eq!(here.matches("read_whole(").count(), 2);
        assert_eq!(here.matches("from_slice(").count(), 1);
        assert_eq!(here.matches("card_of(").count(), 2);
        let pass = &here[here.find("pubfnpass(").unwrap()..];
        assert!(pass.find("take(&path)").unwrap() < pass.find("card_of(&bytes").unwrap());
    }

    #[test]
    fn the_stage_event_has_one_sender_and_its_card_no_token() {
        // It goes to the window of its tab, and to no other (`windows.rs`).
        let call = ["\"sta", "ge\""].concat();
        assert_eq!(here().matches(&call).count(), 1);
        assert_eq!(here().matches("emit").count(), 1);
        assert!(here().contains(&format!(
            "letmutshown=inbox.limited(done.cards,at);leton=app.state::<Broadcast>().is_on();letwords=inbox.frame().tick(on,crate::approval::now_ms());shown.extend(words.into_iter().map(Shown::Frame));forshownin&shown{{crate::windows::emit_tab(&app,shown.tab(),{call},shown);}}"
        )));
        // What is sent is a card, a count of the work rail or a word of the
        // state frame. The last two hold no text.
        let rail = code(include_str!("stage_rail.rs"));
        assert!(rail.contains("pubenumShown{Card(Card),More(More),Frame(Said),}"));
        assert!(rail.contains("pubstructMore{pubtab:u32,pubevent:&'staticstr,pubcount:u32,}"));
        for (name, source) in [
            ("main.rs", include_str!("main.rs")),
            ("stage.rs", include_str!("stage.rs")),
            ("pty.rs", include_str!("pty.rs")),
            ("agent_link.rs", include_str!("agent_link.rs")),
            ("broadcast.rs", include_str!("broadcast.rs")),
        ] {
            assert!(!code(source).contains(&call), "{name}");
        }
        assert!(here().contains("pubstructCard{pubtab:u32,#[serde(flatten)]pubevent:Event,}"));
        let hook = code(include_str!("stage_hook.rs"));
        let events =
            &hook[hook.find("pubenumEvent{").unwrap()..hook.find("pubstructDrop{").unwrap()];
        assert!(!events.contains("token") && !events.contains("session"));
    }

    #[test]
    fn nothing_from_a_drop_is_part_of_a_path() {
        let here = here();
        for no in [
            ".join(",
            "format!",
            "PathBuf::from",
            "Path::new",
            "with_file_name",
            "with_extension",
            "stage_dir::make",
            "stage_dir::put",
            "fs::write",
            "File::create",
        ] {
            assert!(!here.contains(no), "{no}");
        }
        assert_eq!(here.matches("stage_dir::find(p,&INBOX)").count(), 2);
        // Every path is the folder's own listing.
        assert_eq!(here.matches("letpath=entry.path();").count(), 2);
    }

    /// The clear at start and beside each switch, and the one start.
    #[test]
    fn main_starts_the_reader_once_and_tells_it_of_each_switch() {
        let main = code(include_str!("main.rs"));
        assert_eq!(
            main.matches("stage_inbox::start(app.handle().clone());")
                .count(),
            1
        );
        assert_eq!(
            main.matches(".switched(profile_folder().as_deref(),was_on,view.on)")
                .count(),
            2
        );
        // The two switches, and a window that is gone.
        assert_eq!(main.matches("state::<stage_inbox::Inbox>()").count(), 3);
        assert_eq!(
            main.matches(".manage(stage_inbox::Inbox::default())")
                .count(),
            1
        );
        assert!(main.find("stage_inbox::start(") < main.find("front::open_main(app)?;"));
    }
}
