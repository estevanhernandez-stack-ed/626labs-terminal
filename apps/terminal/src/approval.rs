//! The approval gate. One state machine per proposal; the machine is the only
//! thing that decides whether a command may reach a shell.
//!
//! Flow: Proposed, then Decided(choice), then Running. A proposal can also
//! end as Denied, Expired or Withdrawn. The only way a proposed command comes
//! out of this module is `on_run_approved`, and it hands back the command and
//! the tab recorded from the ORIGINAL Propose, never fields from RunApproved.
//! A choice comes from the person at the bar (`decide`), or from a paired phone
//! whose answer the Agent checked (`on_phone_decision`).
//! `on_timed_run` is the one other path: a RunApproved the Terminal never saw
//! a Propose for (a live timed approval the Agent already holds).
//!
//! The machine is also the gate for a recipe's result: `on_finished` hands
//! out one RunFinished, only for a running command whose bar said that its
//! output goes back, only with the tab and nonce it was started with, and
//! never once the person typed in that tab.
//!
//! While a proposal is open (Proposed or Decided), nothing that the person
//! types, pastes or quotes goes to the shell of its tab (`may_type`). The
//! approved line is written as it is, so text left at the prompt would run in
//! front of it.
//!
//! Every method that depends on the clock takes `now` (ms since the epoch) so
//! the tests need no clock.

use crate::folder;
use pipe::{is_valid_choice, Message, RecipeRef};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

#[cfg(all(test, unix))]
use pipe::text::MAX_UNIX_LINE_BYTES;

const MAX_COMMAND_CHARS: usize = 4096;
const MAX_LABEL_CHARS: usize = 200;
/// Proposals waiting for an answer at one time. More are denied unseen.
const MAX_OPEN: usize = 8;
/// The most output `on_finished` reads. The window keeps about 1,000 lines.
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// Entries kept for the bar's view. Ids are remembered beyond this (see `seen`).
const MAX_ENTRIES: usize = 200;
/// What Quote to tab says while the request of its tab waits.
pub const TYPING_HELD: &str = "Answer the request in this tab first.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Proposed,
    /// The person chose; the Agent has not sent RunApproved yet.
    Decided(String),
    /// The command was handed out once. Holds the choice, or "timed".
    Running(String),
    Denied,
    Expired,
    Withdrawn,
}

impl State {
    fn word(&self) -> &'static str {
        match self {
            State::Proposed => "proposed",
            State::Decided(_) => "decided",
            State::Running(_) => "running",
            State::Denied => "denied",
            State::Expired => "expired",
            State::Withdrawn => "withdrawn",
        }
    }
    fn is_open(&self) -> bool {
        matches!(self, State::Proposed | State::Decided(_))
    }
}

/// What the person reads when a tab cannot move to another window.
pub const MOVE_WAITS: &str = "A request waits in this tab. Answer it first.";
pub const MOVE_OWES: &str =
    "This tab's command reports its end to the Lab. The tab can move when the command ends.";

struct Entry {
    tab: Option<u32>,
    sender_name: String,
    sender_kind: String,
    folder: String,
    command: String,
    recipe: Option<RecipeRef>,
    choices: Vec<String>,
    expires_at_ms: u64,
    label: Option<String>,
    state: State,
    /// The exit code and the last lines go back to the Lab.
    return_result: bool,
    /// Set when the tab's shell can report its end (`shell_report`).
    nonce: Option<String>,
    /// The person typed in the tab: their input could be in the output.
    typed: bool,
    /// The one RunFinished is out, or was refused for good.
    reported: bool,
    /// The answer came from a paired phone.
    by_phone: bool,
}

/// What the window draws. Plain text only; the window sets it with textContent.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BarView {
    pub id: String,
    pub tab: Option<u32>,
    pub sender_name: String,
    /// Words for the sender kind: "a connected app" or "your agent key".
    pub sender_words: String,
    pub command: String,
    /// The command again, in runs, for the marks on the bar (`pieces`).
    pub command_pieces: Vec<Piece>,
    pub folder: String,
    pub recipe_title: Option<String>,
    pub choices: Vec<String>,
    pub expires_at_ms: u64,
    pub label: Option<String>,
    pub state: String,
    pub choice: Option<String>,
    /// The bar then says that the output goes back.
    pub return_result: bool,
    /// The bar then says that the answer came from a phone.
    pub by_phone: bool,
}

/// A run of a command's characters. `odd` runs hold only characters outside
/// ASCII, and the bar marks them.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub odd: bool,
}

/// The command in runs, in its own order: joined, they are the command.
///
/// A letter of another alphabet can look the same as an ASCII one, and a
/// non-breaking space looks like a space. They are not refused: a task text
/// in another language, or with a symbol, is normal. The bar marks them, so
/// that the person sees where the line is not what it looks like.
pub fn pieces(command: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for c in command.chars() {
        let odd = !c.is_ascii();
        match out.last_mut() {
            Some(last) if last.odd == odd => last.text.push(c),
            _ => out.push(Piece {
                text: c.to_string(),
                odd,
            }),
        }
    }
    out
}

pub fn sender_words(kind: &str) -> &'static str {
    match kind {
        "oauth" => "a connected app",
        "agent" => "your agent key",
        _ => "an unknown sender",
    }
}

/// Why a Propose never became a bar. Plain words for the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    BadCommand,
    BadFolder,
    TooMany,
}

impl Reason {
    pub fn message(&self) -> &'static str {
        match self {
            Reason::BadCommand => {
                "A request to run a command was refused: the command is not allowed."
            }
            Reason::BadFolder => {
                "A request to run a command was refused: the folder is not allowed."
            }
            Reason::TooMany => "A request to run a command was refused: too many are waiting.",
        }
    }
}

/// The command must be one visible line of plain text.
pub fn check_command(command: &str) -> Result<(), Reason> {
    if command.trim().is_empty()
        || command.chars().count() > MAX_COMMAND_CHARS
        || command.chars().any(|c| c.is_control() && c != '\t')
        || pipe::text::has_hidden(command)
    {
        return Err(Reason::BadCommand);
    }
    // What zsh or bash would change in a typed line: see the shared rule.
    #[cfg(unix)]
    if pipe::text::runs_as_shown(command).is_err() {
        return Err(Reason::BadCommand);
    }
    Ok(())
}

pub struct ProposeIn {
    pub id: String,
    pub sender_name: String,
    pub sender_kind: String,
    pub folder: String,
    pub command: String,
    pub recipe: Option<RecipeRef>,
    pub choices: Vec<String>,
    pub expires_at_ms: u64,
    pub return_result: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProposeOutcome {
    /// Open a tab here, then call `bind_tab`.
    Accepted { folder: PathBuf },
    /// Nothing runnable exists. Send Decision deny.
    Refused(Reason),
    /// The id was seen before. Do nothing.
    Duplicate,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecideError {
    Unknown,
    /// Not in Proposed (already decided, ended, or never offered).
    WrongState,
    NotOffered,
    Expired,
}

impl DecideError {
    pub fn message(&self) -> &'static str {
        match self {
            DecideError::Unknown => "That request is not known.",
            DecideError::WrongState => "That request already has an answer.",
            DecideError::NotOffered => "That choice is not offered.",
            DecideError::Expired => "That request expired.",
        }
    }
}

#[derive(Default)]
pub struct Machine {
    entries: HashMap<String, Entry>,
    order: Vec<String>,
    /// Every id ever accepted or refused. Never pruned: a RunApproved for an
    /// id here is never a timed run, however old the entry is.
    seen: HashSet<String>,
}

impl Machine {
    pub fn knows(&self, id: &str) -> bool {
        self.seen.contains(id)
    }

    /// True while any proposal waits for the person's answer. The window
    /// stays above other windows while this holds, so the bar is seen.
    #[cfg(test)]
    pub fn any_waiting(&self) -> bool {
        !self.waiting_tabs().is_empty()
    }

    /// The tabs with a proposal that waits for the person's answer. The
    /// window of such a tab stays above other windows, so the bar is seen.
    pub fn waiting_tabs(&self) -> Vec<u32> {
        let mut tabs: Vec<u32> = self
            .entries
            .values()
            .filter(|e| e.state == State::Proposed)
            .filter_map(|e| e.tab)
            .collect();
        tabs.sort_unstable();
        tabs.dedup();
        tabs
    }

    fn open_count(&self) -> usize {
        self.entries.values().filter(|e| e.state.is_open()).count()
    }

    fn remember(&mut self, id: &str, entry: Entry) {
        self.seen.insert(id.to_owned());
        self.entries.insert(id.to_owned(), entry);
        self.order.push(id.to_owned());
        while self.order.len() > MAX_ENTRIES {
            // Drop the oldest entry that is finished. Open ones stay.
            let Some(pos) = self
                .order
                .iter()
                .position(|k| self.entries.get(k).is_none_or(|e| !e.state.is_open()))
            else {
                break;
            };
            let k = self.order.remove(pos);
            self.entries.remove(&k);
        }
    }

    fn dead_entry(p: &ProposeIn, state: State) -> Entry {
        Entry {
            tab: None,
            sender_name: p.sender_name.clone(),
            sender_kind: p.sender_kind.clone(),
            folder: p.folder.clone(),
            command: p.command.clone(),
            recipe: p.recipe.clone(),
            choices: Vec::new(),
            expires_at_ms: p.expires_at_ms,
            label: None,
            state,
            return_result: false,
            nonce: None,
            typed: false,
            reported: false,
            by_phone: false,
        }
    }

    pub fn on_propose(&mut self, p: ProposeIn) -> ProposeOutcome {
        if self.seen.contains(&p.id) {
            return ProposeOutcome::Duplicate;
        }
        if let Err(r) = check_command(&p.command) {
            let e = Self::dead_entry(&p, State::Denied);
            self.remember(&p.id, e);
            return ProposeOutcome::Refused(r);
        }
        let folder = match folder::check_folder(&p.folder) {
            Ok(f) => f,
            Err(_) => {
                let e = Self::dead_entry(&p, State::Denied);
                self.remember(&p.id, e);
                return ProposeOutcome::Refused(Reason::BadFolder);
            }
        };
        if self.open_count() >= MAX_OPEN {
            let e = Self::dead_entry(&p, State::Denied);
            self.remember(&p.id, e);
            return ProposeOutcome::Refused(Reason::TooMany);
        }
        let choices: Vec<String> = p
            .choices
            .iter()
            .filter(|c| is_valid_choice(c))
            .cloned()
            .collect();
        let id = p.id.clone();
        // Only a recipe can send its result back.
        let return_result = p.return_result && p.recipe.is_some();
        self.remember(
            &id,
            Entry {
                tab: None,
                sender_name: p.sender_name,
                sender_kind: p.sender_kind,
                folder: p.folder,
                command: p.command,
                recipe: p.recipe,
                choices,
                expires_at_ms: p.expires_at_ms,
                label: None,
                state: State::Proposed,
                return_result,
                nonce: None,
                typed: false,
                reported: false,
                by_phone: false,
            },
        );
        ProposeOutcome::Accepted { folder }
    }

    /// Why a tab cannot move to another window now, or nothing.
    pub fn holds_tab(&self, tab: u32) -> Option<&'static str> {
        let mine = || self.entries.values().filter(|e| e.tab == Some(tab));
        if mine().any(|e| e.state.is_open()) {
            return Some(MOVE_WAITS);
        }
        // The page finds the command's end with marks in its own screen,
        // and they do not move with the tab.
        let owes = |e: &Entry| {
            e.return_result
                && e.nonce.is_some()
                && !e.reported
                && matches!(e.state, State::Running(_))
        };
        if mine().any(owes) {
            return Some(MOVE_OWES);
        }
        None
    }

    /// The bar of the request that a tab was opened for, as it stands, for
    /// the window that the tab moves to.
    pub fn bar_of(&self, tab: u32) -> Option<BarView> {
        let id = self
            .order
            .iter()
            .rev()
            .find(|id| self.entries.get(*id).is_some_and(|e| e.tab == Some(tab)))?;
        self.view(id)
    }

    /// Ties the proposal to the tab whose shell was just opened.
    pub fn bind_tab(&mut self, id: &str, tab: u32) {
        if let Some(e) = self.entries.get_mut(id) {
            e.tab = Some(tab);
        }
    }

    /// True when the tab for `id` must be able to report its end.
    pub fn returns_result(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.return_result)
    }

    /// Keeps the nonce the tab's shell was started with.
    pub fn arm(&mut self, id: &str, nonce: String) {
        if let Some(e) = self.entries.get_mut(id) {
            if e.return_result {
                e.nonce = Some(nonce);
            }
        }
    }

    /// Text from the person for the shell of `tab`: keys, a paste or a quote.
    /// True when it may be written now; it then counts as typed. False while
    /// a request in this tab waits for its answer or for the Agent: the line
    /// that runs is the line on the bar, with nothing in front of it.
    pub fn may_type(&mut self, tab: u32) -> bool {
        let waits = |e: &Entry| e.tab == Some(tab) && e.state.is_open();
        if self.entries.values().any(waits) {
            return false;
        }
        self.on_typed(tab);
        true
    }

    /// The person typed in `tab`. From here on nothing from it is sent.
    pub fn on_typed(&mut self, tab: u32) {
        for e in self.entries.values_mut() {
            if e.tab == Some(tab) {
                e.typed = true;
            }
        }
    }

    /// The window saw the command in `tab` end. Returns the one RunFinished
    /// to send, scrubbed and capped, or `None` when anything is not right:
    /// not running, not a recipe that returns its result, another tab or
    /// nonce, sent before, or the person typed in the tab.
    pub fn on_finished(
        &mut self,
        tab: u32,
        nonce: &str,
        exit_code: i64,
        output: &str,
    ) -> Option<Message> {
        let (id, e) = self.entries.iter_mut().find(|(_, e)| {
            e.tab == Some(tab) && e.return_result && e.nonce.as_deref() == Some(nonce)
        })?;
        if !matches!(e.state, State::Running(_)) || e.reported {
            return None;
        }
        // The command ended once. There is no second try.
        e.reported = true;
        if e.typed || output.len() > MAX_OUTPUT_BYTES || !pipe::exit_code_ok(exit_code) {
            return None;
        }
        Some(Message::RunFinished {
            id: id.clone(),
            exit_code,
            // Blank lines at the end say nothing and use up the 20.
            tail: pipe::clean_tail(output.trim_end()),
        })
    }

    /// The shell could not start: nothing can run. True when the proposal
    /// was still waiting (the caller then sends Decision deny).
    pub fn on_spawn_failed(&mut self, id: &str) -> bool {
        match self.entries.get_mut(id) {
            Some(e) if e.state == State::Proposed => {
                e.state = State::Denied;
                true
            }
            _ => false,
        }
    }

    /// The person's choice. Only from Proposed, and only a choice the proposal
    /// offered or "deny". Returns the Decision to send.
    pub fn decide(&mut self, id: &str, choice: &str, now: u64) -> Result<Message, DecideError> {
        let e = self.entries.get_mut(id).ok_or(DecideError::Unknown)?;
        if e.state != State::Proposed {
            return Err(DecideError::WrongState);
        }
        if now >= e.expires_at_ms {
            e.state = State::Expired;
            return Err(DecideError::Expired);
        }
        let offered =
            choice == "deny" || (is_valid_choice(choice) && e.choices.iter().any(|c| c == choice));
        if !offered {
            return Err(DecideError::NotOffered);
        }
        e.state = if choice == "deny" {
            State::Denied
        } else {
            State::Decided(choice.to_owned())
        };
        Ok(Message::Decision {
            id: id.to_owned(),
            choice: choice.to_owned(),
        })
    }

    /// The Agent checked an answer from a paired phone, and it came first. It
    /// is once or deny, never a timed choice. Deny also ends a proposal the
    /// person just approved here; once never undoes a deny or an end. Running
    /// still takes the Agent's RunApproved. True when the state changed.
    pub fn on_phone_decision(&mut self, id: &str, choice: &str, now: u64) -> bool {
        let Some(e) = self.entries.get_mut(id).filter(|e| e.state.is_open()) else {
            return false;
        };
        e.state = match choice {
            "deny" => State::Denied,
            _ if now >= e.expires_at_ms => State::Expired,
            "once" if e.choices.iter().any(|c| c == "once") => State::Decided("phone".to_owned()),
            _ => return false,
        };
        e.by_phone = matches!(choice, "once" | "deny") && e.state != State::Expired;
        true
    }

    /// The Agent says run it. Allowed once, only from Decided with a real
    /// choice, only before expiry, and only when the folder, the command and
    /// what the bar said about the output match the proposal. A mismatch ends the proposal as Withdrawn. The command
    /// returned is the proposal's own.
    pub fn on_run_approved(
        &mut self,
        id: &str,
        folder: &str,
        command: &str,
        now: u64,
        return_result: bool,
    ) -> Option<(u32, String)> {
        let e = self.entries.get_mut(id)?;
        let choice = match &e.state {
            State::Decided(c) if c != "deny" => c.clone(),
            _ => return None,
        };
        if now >= e.expires_at_ms {
            e.state = State::Expired;
            return None;
        }
        if folder != e.folder || command != e.command || return_result != e.return_result {
            e.state = State::Withdrawn;
            return None;
        }
        let tab = e.tab?;
        e.state = State::Running(choice);
        Some((tab, e.command.clone()))
    }

    /// A RunApproved for an id never seen as a Propose: a live timed approval.
    /// The folder gets the same checks as a proposal's. Returns the checked
    /// folder to open a tab at; the caller then calls `bind_tab`.
    pub fn on_timed_run(
        &mut self,
        id: &str,
        folder_text: &str,
        command: &str,
        label: &str,
        return_result: bool,
    ) -> Option<PathBuf> {
        if self.seen.contains(id) {
            return None;
        }
        check_command(command).ok()?;
        let folder = folder::check_folder(folder_text).ok()?;
        let label: String = label
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_LABEL_CHARS)
            .collect();
        self.remember(
            id,
            Entry {
                tab: None,
                sender_name: String::new(),
                sender_kind: String::new(),
                folder: folder_text.to_owned(),
                command: command.to_owned(),
                recipe: None,
                choices: Vec::new(),
                expires_at_ms: 0,
                label: Some(label),
                state: State::Running("timed".to_owned()),
                return_result,
                nonce: None,
                typed: false,
                reported: false,
                by_phone: false,
            },
        );
        Some(folder)
    }

    /// Withdrawn only from Proposed or Decided. True when the state changed.
    pub fn on_withdraw(&mut self, id: &str) -> bool {
        match self.entries.get_mut(id) {
            Some(e) if e.state.is_open() => {
                e.state = State::Withdrawn;
                true
            }
            _ => false,
        }
    }

    /// The person closed the tab: whatever waited on it can no longer run.
    pub fn on_tab_closed(&mut self, tab: u32) -> Vec<String> {
        let mut changed = Vec::new();
        for (id, e) in self.entries.iter_mut() {
            if e.tab == Some(tab) && e.state.is_open() {
                e.state = State::Withdrawn;
                changed.push(id.clone());
            }
        }
        changed
    }

    /// Expires what ran out of time. Returns the ids that changed.
    pub fn tick(&mut self, now: u64) -> Vec<String> {
        let mut changed = Vec::new();
        for (id, e) in self.entries.iter_mut() {
            if e.state.is_open() && now >= e.expires_at_ms {
                e.state = State::Expired;
                changed.push(id.clone());
            }
        }
        changed
    }

    #[cfg(test)]
    pub fn state_of(&self, id: &str) -> Option<State> {
        self.entries.get(id).map(|e| e.state.clone())
    }

    pub fn view(&self, id: &str) -> Option<BarView> {
        let e = self.entries.get(id)?;
        let choice = match &e.state {
            State::Decided(c) | State::Running(c) => Some(c.clone()),
            State::Denied => Some("deny".to_owned()),
            _ => None,
        };
        Some(BarView {
            id: id.to_owned(),
            tab: e.tab,
            sender_name: e.sender_name.clone(),
            sender_words: sender_words(&e.sender_kind).to_owned(),
            command: e.command.clone(),
            command_pieces: pieces(&e.command),
            folder: e.folder.clone(),
            recipe_title: e.recipe.as_ref().map(|r| r.title.clone()),
            choices: e.choices.clone(),
            expires_at_ms: e.expires_at_ms,
            label: e.label.clone(),
            state: e.state.word().to_owned(),
            choice,
            return_result: e.return_result,
            by_phone: e.by_phone,
        })
    }
}

/// The managed state.
#[derive(Default)]
pub struct Approvals(pub Mutex<Machine>);

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The Rust half of `approval_decide`: decide, then write the Decision frame.
/// The state changes first; if the write fails the proposal stays Decided and
/// ends as Expired when no RunApproved comes.
pub fn decide_and_send<W: std::io::Write>(
    approvals: &Approvals,
    id: &str,
    choice: &str,
    now: u64,
    out: &mut W,
) -> Result<(), String> {
    let msg = {
        let mut m = approvals
            .0
            .lock()
            .map_err(|_| "approvals are unavailable")?;
        m.decide(id, choice, now)
            .map_err(|e| e.message().to_owned())?
    };
    pipe::write_frame(out, &msg).map_err(|_| "The Agent is not connected.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000;
    const LATER: u64 = 10_000;

    fn tmp() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    fn pin(id: &str) -> ProposeIn {
        ProposeIn {
            id: id.into(),
            sender_name: "Lab".into(),
            sender_kind: "oauth".into(),
            folder: tmp(),
            command: "npm test".into(),
            recipe: None,
            choices: vec!["once".into(), "1d".into(), "deny".into()],
            expires_at_ms: LATER,
            return_result: false,
        }
    }

    const NONCE: &str = "0123456789abcdef";

    /// A recipe that returns its result, in tab 7.
    fn reporting(m: &mut Machine, id: &str) {
        let mut p = pin(id);
        p.recipe = Some(RecipeRef {
            name: "test".into(),
            title: "Run the tests".into(),
        });
        p.return_result = true;
        assert!(matches!(m.on_propose(p), ProposeOutcome::Accepted { .. }));
        assert!(m.returns_result(id));
        m.bind_tab(id, 7);
        m.arm(id, NONCE.into());
    }

    fn running(m: &mut Machine, id: &str) {
        reporting(m, id);
        m.decide(id, "once", NOW).unwrap();
        assert!(m
            .on_run_approved(id, &tmp(), "npm test", NOW, true)
            .is_some());
    }

    #[test]
    fn a_finished_recipe_reports_once_scrubbed_and_capped() {
        let mut m = Machine::default();
        running(&mut m, "a");
        assert!(m.view("a").unwrap().return_result);
        let mut out: Vec<String> = (1..=30).map(|i| format!("line {i}")).collect();
        out.push("password=hunter2".into());
        let got = m.on_finished(7, NONCE, 3, &(out.join("\n") + "\n \n\n"));
        let mut want = out[11..30].join("\n");
        want.push_str("\npassword=[hidden]");
        assert_eq!(
            got,
            Some(Message::RunFinished {
                id: "a".into(),
                exit_code: 3,
                tail: want
            })
        );
        // Twice is refused.
        assert_eq!(m.on_finished(7, NONCE, 3, "again"), None);
    }

    #[test]
    fn a_finish_needs_the_right_tab_and_nonce() {
        let mut m = Machine::default();
        running(&mut m, "a");
        assert_eq!(m.on_finished(8, NONCE, 0, "x"), None);
        assert_eq!(m.on_finished(7, "0123456789abcdee", 0, "x"), None);
        assert_eq!(m.on_finished(7, "", 0, "x"), None);
        // A wrong one does not use up the right one.
        assert!(m.on_finished(7, NONCE, 0, "x").is_some());
    }

    #[test]
    fn a_finish_before_the_run_is_refused() {
        let mut m = Machine::default();
        reporting(&mut m, "a");
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
        m.decide("a", "once", NOW).unwrap();
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
        m.on_run_approved("a", &tmp(), "npm test", NOW, true)
            .unwrap();
        assert!(m.on_finished(7, NONCE, 0, "x").is_some());
        // Denied: never.
        reporting(&mut m, "b");
        m.bind_tab("b", 9);
        m.decide("b", "deny", NOW).unwrap();
        assert_eq!(m.on_finished(9, NONCE, 0, "x"), None);
    }

    fn odd(command: &str) -> Vec<String> {
        pieces(command)
            .into_iter()
            .filter(|p| p.odd)
            .map(|p| p.text)
            .collect()
    }

    #[test]
    fn the_bar_gets_the_command_in_runs_that_join_to_the_command() {
        for command in [
            "npm test",
            "claude 'fix the caf\u{e9} menu' --worktree",
            "\u{430}pt install",
            "git\u{a0}status",
            "echo \u{2764}\u{fe0f}",
            "\u{e9}",
            "a\tb",
        ] {
            let joined: String = pieces(command).into_iter().map(|p| p.text).collect();
            assert_eq!(joined, command);
            // No two runs of the same kind side by side, and none empty.
            let runs = pieces(command);
            assert!(runs.iter().all(|p| !p.text.is_empty()));
            assert!(runs.windows(2).all(|w| w[0].odd != w[1].odd), "{command:?}");
        }
        assert!(pieces("").is_empty());
    }

    #[test]
    fn a_character_outside_ascii_is_marked_and_nothing_else_is() {
        assert!(odd("npm test -- --watch=false 'a b' \"c\" ~!@#$%^&*()_+{}|:<>?").is_empty());
        assert!(odd("a\tb").is_empty());
        // A Cyrillic letter that looks like "a", and a non-breaking space.
        assert_eq!(odd("\u{430}pt install"), ["\u{430}"]);
        assert_eq!(odd("git\u{a0}status"), ["\u{a0}"]);
        // A normal task text is marked too, and still accepted.
        assert_eq!(odd("claude 'fix the caf\u{e9} menu'"), ["\u{e9}"]);
        assert_eq!(odd("echo \u{2764}\u{fe0f} ok"), ["\u{2764}\u{fe0f}"]);
        assert_eq!(
            check_command("claude 'fix the caf\u{e9} menu'").is_ok(),
            cfg!(windows)
        );
        // The view carries the runs of the proposal's own command.
        let mut m = Machine::default();
        let mut p = pin("a");
        p.command = "git\u{a0}status".into();
        if cfg!(windows) {
            assert!(matches!(m.on_propose(p), ProposeOutcome::Accepted { .. }));
            let v = m.view("a").unwrap();
            assert_eq!(v.command_pieces, pieces(&v.command));
            assert_eq!(v.command_pieces.iter().filter(|p| p.odd).count(), 1);
        }
    }

    /// Text left at the prompt would run in front of the approved line.
    #[test]
    fn nothing_is_typed_in_a_tab_while_its_request_waits() {
        let mut m = Machine::default();
        reporting(&mut m, "a");
        // Before a tab is tied to it, and in any other tab.
        assert!(m.may_type(8));
        m.bind_tab("a", 7);
        assert!(!m.may_type(7));
        assert!(m.may_type(8));
        // Answered, and the Agent has not said run yet.
        m.decide("a", "once", NOW).unwrap();
        assert!(!m.may_type(7));
        m.on_run_approved("a", &tmp(), "npm test", NOW, true)
            .unwrap();
        // Text that was held was never typed: the result still goes back.
        assert!(m.on_finished(7, NONCE, 0, "x").is_some());
        // Running: the tab is the person's again, and typing counts.
        let mut m = Machine::default();
        running(&mut m, "a");
        assert!(m.may_type(7));
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
    }

    #[test]
    fn a_request_that_ended_without_a_run_frees_its_tab() {
        let mut m = Machine::default();
        proposed(&mut m, "denied");
        m.decide("denied", "deny", NOW).unwrap();
        assert!(m.may_type(7));
        let mut m = Machine::default();
        proposed(&mut m, "expired");
        assert!(!m.may_type(7));
        m.tick(LATER);
        assert!(m.may_type(7));
        let mut m = Machine::default();
        proposed(&mut m, "withdrawn");
        assert!(m.on_withdraw("withdrawn"));
        assert!(m.may_type(7));
        let mut m = Machine::default();
        proposed(&mut m, "phone");
        assert!(m.on_phone_decision("phone", "deny", NOW));
        assert!(m.may_type(7));
    }

    #[test]
    fn typing_in_the_tab_means_nothing_is_sent() {
        // After the run started.
        let mut m = Machine::default();
        running(&mut m, "a");
        m.on_typed(7);
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
        // Before the person even approved.
        let mut m = Machine::default();
        reporting(&mut m, "a");
        m.on_typed(7);
        m.decide("a", "once", NOW).unwrap();
        m.on_run_approved("a", &tmp(), "npm test", NOW, true)
            .unwrap();
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
        // Typing in another tab does not matter.
        let mut m = Machine::default();
        running(&mut m, "a");
        m.on_typed(8);
        assert!(m.on_finished(7, NONCE, 0, "x").is_some());
    }

    #[test]
    fn without_the_flag_nothing_is_sent() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert!(!m.returns_result("a"));
        // A nonce is not even kept.
        m.arm("a", NONCE.into());
        m.decide("a", "once", NOW).unwrap();
        m.on_run_approved("a", &tmp(), "npm test", NOW, false)
            .unwrap();
        assert_eq!(m.on_finished(7, NONCE, 0, "x"), None);
        assert!(!m.view("a").unwrap().return_result);
        // The flag on a free command (no recipe) does not count.
        let mut p = pin("b");
        p.return_result = true;
        m.on_propose(p);
        assert!(!m.returns_result("b"));
    }

    #[test]
    fn a_run_that_changes_the_flag_is_withdrawn() {
        // The bar did not say that output goes back.
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "once", NOW).unwrap();
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, true), None);
        assert_eq!(m.state_of("a"), Some(State::Withdrawn));
    }

    #[test]
    fn a_timed_run_reports_only_with_the_flag() {
        let mut m = Machine::default();
        m.on_timed_run("t", &tmp(), "npm test", "Tests", true)
            .unwrap();
        m.bind_tab("t", 4);
        m.arm("t", NONCE.into());
        assert!(m.view("t").unwrap().return_result);
        assert!(m.on_finished(4, NONCE, 1, "x").is_some());
        m.on_timed_run("u", &tmp(), "npm test", "Tests", false)
            .unwrap();
        m.bind_tab("u", 5);
        m.arm("u", NONCE.into());
        assert_eq!(m.on_finished(5, NONCE, 1, "x"), None);
    }

    #[test]
    fn an_exit_code_or_an_output_out_of_range_is_refused() {
        let mut m = Machine::default();
        running(&mut m, "a");
        assert_eq!(m.on_finished(7, NONCE, 1 << 40, "x"), None);
        let mut m = Machine::default();
        running(&mut m, "a");
        let big = "x".repeat(MAX_OUTPUT_BYTES + 1);
        assert_eq!(m.on_finished(7, NONCE, 0, &big), None);
    }

    #[test]
    fn a_tab_with_a_request_that_waits_or_a_result_that_is_owed_cannot_move() {
        let mut m = Machine::default();
        assert_eq!(m.holds_tab(7), None);
        // It waits for the person, or for the run after the phone's yes.
        proposed(&mut m, "a");
        assert_eq!(m.holds_tab(7), Some(MOVE_WAITS));
        assert_eq!(m.holds_tab(8), None);
        assert!(m.on_phone_decision("a", "once", NOW));
        assert_eq!(m.holds_tab(7), Some(MOVE_WAITS));
        m.on_withdraw("a");
        assert_eq!(m.holds_tab(7), None);
        // Denied: nothing holds the tab.
        proposed(&mut m, "b");
        m.decide("b", "deny", NOW).unwrap();
        assert_eq!(m.holds_tab(7), None);
        // A command that runs and reports its end: until it has.
        let mut m = Machine::default();
        running(&mut m, "c");
        assert_eq!(m.holds_tab(7), Some(MOVE_OWES));
        assert!(m.on_finished(7, NONCE, 0, "ok").is_some());
        assert_eq!(m.holds_tab(7), None);
        // A command that runs and reports nothing does not hold the tab.
        let mut m = Machine::default();
        proposed(&mut m, "d");
        m.decide("d", "once", NOW).unwrap();
        assert!(m
            .on_run_approved("d", &tmp(), "npm test", NOW, false)
            .is_some());
        assert_eq!(m.holds_tab(7), None);
    }

    #[test]
    fn the_bar_of_a_tab_is_the_one_of_its_newest_request() {
        let mut m = Machine::default();
        assert!(m.bar_of(7).is_none());
        proposed(&mut m, "a");
        m.decide("a", "deny", NOW).unwrap();
        assert_eq!(m.bar_of(7).map(|v| v.id), Some("a".to_owned()));
        assert!(m.bar_of(8).is_none());
        proposed(&mut m, "b");
        m.bind_tab("b", 9);
        assert_eq!(m.bar_of(7).map(|v| v.id), Some("a".to_owned()));
        assert_eq!(m.bar_of(9).map(|v| v.id), Some("b".to_owned()));
        // A later request of the same tab: its bar is the one that shows.
        proposed(&mut m, "c");
        assert_eq!(m.bar_of(7).map(|v| v.id), Some("c".to_owned()));
        assert_eq!(m.bar_of(9).map(|v| v.id), Some("b".to_owned()));
    }

    fn proposed(m: &mut Machine, id: &str) {
        assert!(matches!(
            m.on_propose(pin(id)),
            ProposeOutcome::Accepted { .. }
        ));
        m.bind_tab(id, 7);
    }

    #[test]
    fn a_phones_answer_moves_the_bar_but_runs_nothing_by_itself() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert!(m.on_phone_decision("a", "once", NOW));
        assert_eq!(m.state_of("a"), Some(State::Decided("phone".into())));
        // The bar is closed for the person, and the window may drop back.
        assert_eq!(m.decide("a", "30d", NOW), Err(DecideError::WrongState));
        assert!(!m.any_waiting());
        let p = pin("a");
        // The run still needs the Agent's word, with the same strings.
        assert!(m
            .on_run_approved("a", &p.folder, &p.command, NOW, false)
            .is_some());
        let v = m.view("a").unwrap();
        assert_eq!((v.state.as_str(), v.by_phone), ("running", true));
        assert!(m
            .on_run_approved("a", &p.folder, &p.command, NOW, false)
            .is_none());

        proposed(&mut m, "b");
        assert!(m.on_phone_decision("b", "once", NOW));
        assert!(m
            .on_run_approved("b", &p.folder, "other", NOW, false)
            .is_none());
    }

    #[test]
    fn a_phones_deny_always_wins_and_its_once_never_undoes_a_deny() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "1d", NOW).unwrap();
        assert!(m.on_phone_decision("a", "deny", NOW));
        assert_eq!(m.state_of("a"), Some(State::Denied));
        assert!(m.view("a").unwrap().by_phone);

        proposed(&mut m, "b");
        m.decide("b", "deny", NOW).unwrap();
        assert!(!m.on_phone_decision("b", "once", NOW));
        assert_eq!(m.state_of("b"), Some(State::Denied));
        assert!(!m.view("b").unwrap().by_phone);
    }

    #[test]
    fn a_phone_cannot_answer_late_with_a_timed_choice_or_for_an_unknown_id() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        for choice in ["1d", "30d", "phone", "", "ONCE"] {
            assert!(!m.on_phone_decision("a", choice, NOW), "{choice}");
        }
        assert_eq!(m.state_of("a"), Some(State::Proposed));
        assert!(!m.on_phone_decision("zzz", "once", NOW));
        assert!(m.on_phone_decision("a", "once", LATER));
        assert_eq!(m.state_of("a"), Some(State::Expired));
        assert!(!m.view("a").unwrap().by_phone);
    }

    #[test]
    fn happy_path_runs_the_original_command_once() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        let d = m.decide("a", "once", NOW).unwrap();
        assert_eq!(
            d,
            Message::Decision {
                id: "a".into(),
                choice: "once".into()
            }
        );
        assert_eq!(m.state_of("a"), Some(State::Decided("once".into())));
        assert_eq!(
            m.on_run_approved("a", &tmp(), "npm test", NOW, false),
            Some((7, "npm test".to_owned()))
        );
        assert_eq!(m.state_of("a"), Some(State::Running("once".into())));
        // A second RunApproved never writes again.
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
    }

    #[test]
    fn waiting_holds_only_while_a_proposal_awaits_an_answer() {
        let mut m = Machine::default();
        assert!(!m.any_waiting());
        proposed(&mut m, "a");
        proposed(&mut m, "b");
        assert!(m.any_waiting());
        m.decide("a", "once", NOW).unwrap();
        assert!(m.any_waiting(), "b still waits");
        m.on_withdraw("b");
        assert!(!m.any_waiting());
        proposed(&mut m, "c");
        m.tick(LATER + 1);
        assert!(!m.any_waiting(), "an expired proposal does not wait");
    }

    #[test]
    fn decide_twice_is_refused() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "once", NOW).unwrap();
        assert_eq!(m.decide("a", "deny", NOW), Err(DecideError::WrongState));
        assert_eq!(m.state_of("a"), Some(State::Decided("once".into())));
    }

    #[test]
    fn a_choice_not_offered_is_refused() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert_eq!(m.decide("a", "30d", NOW), Err(DecideError::NotOffered));
        assert_eq!(m.decide("a", "forever", NOW), Err(DecideError::NotOffered));
        assert_eq!(m.decide("a", "", NOW), Err(DecideError::NotOffered));
        assert_eq!(m.state_of("a"), Some(State::Proposed));
        // Deny is always allowed, even when the proposal did not list it.
        let mut p = pin("b");
        p.choices = vec!["once".into()];
        m.on_propose(p);
        assert!(m.decide("b", "deny", NOW).is_ok());
    }

    #[test]
    fn run_before_decide_is_refused() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
        assert_eq!(m.state_of("a"), Some(State::Proposed));
    }

    #[test]
    fn run_after_deny_is_refused() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "deny", NOW).unwrap();
        assert_eq!(m.state_of("a"), Some(State::Denied));
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
        assert_eq!(m.state_of("a"), Some(State::Denied));
    }

    #[test]
    fn run_after_expiry_is_refused() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "once", NOW).unwrap();
        // The clock passed expiry before the tick ran.
        assert_eq!(
            m.on_run_approved("a", &tmp(), "npm test", LATER, false),
            None
        );
        assert_eq!(m.state_of("a"), Some(State::Expired));
        // Through tick as well.
        proposed(&mut m, "b");
        m.decide("b", "once", NOW).unwrap();
        assert_eq!(m.tick(LATER), vec!["b".to_owned()]);
        assert_eq!(m.on_run_approved("b", &tmp(), "npm test", NOW, false), None);
        assert_eq!(m.state_of("b"), Some(State::Expired));
    }

    #[test]
    fn proposed_expires_and_cannot_be_decided() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert_eq!(m.decide("a", "once", LATER), Err(DecideError::Expired));
        assert_eq!(m.state_of("a"), Some(State::Expired));
        proposed(&mut m, "b");
        assert_eq!(m.tick(LATER), vec!["b".to_owned()]);
        assert_eq!(m.decide("b", "once", NOW), Err(DecideError::WrongState));
        // Nothing left to expire.
        assert!(m.tick(LATER + 1).is_empty());
    }

    #[test]
    fn a_running_or_denied_proposal_never_expires() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "once", NOW).unwrap();
        m.on_run_approved("a", &tmp(), "npm test", NOW, false)
            .unwrap();
        proposed(&mut m, "b");
        m.decide("b", "deny", NOW).unwrap();
        assert!(m.tick(LATER * 2).is_empty());
        assert_eq!(m.state_of("a"), Some(State::Running("once".into())));
        assert_eq!(m.state_of("b"), Some(State::Denied));
    }

    #[test]
    fn mismatched_command_or_folder_withdraws() {
        for (folder, command) in [
            (tmp(), "npm test && del *".to_owned()),
            (r"C:\other".to_owned(), "npm test".to_owned()),
            (tmp().to_uppercase() + "x", "npm test".to_owned()),
        ] {
            let mut m = Machine::default();
            proposed(&mut m, "a");
            m.decide("a", "once", NOW).unwrap();
            assert_eq!(m.on_run_approved("a", &folder, &command, NOW, false), None);
            assert_eq!(m.state_of("a"), Some(State::Withdrawn));
            // And the right fields afterwards still do not run.
            assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
        }
    }

    #[test]
    fn withdraw_ends_open_proposals_only() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        assert!(m.on_withdraw("a"));
        assert_eq!(m.state_of("a"), Some(State::Withdrawn));
        assert_eq!(m.decide("a", "once", NOW), Err(DecideError::WrongState));
        assert!(!m.on_withdraw("a"));

        proposed(&mut m, "b");
        m.decide("b", "once", NOW).unwrap();
        assert!(m.on_withdraw("b"));
        assert_eq!(m.on_run_approved("b", &tmp(), "npm test", NOW, false), None);

        // A running proposal stays Running.
        proposed(&mut m, "c");
        m.decide("c", "once", NOW).unwrap();
        m.on_run_approved("c", &tmp(), "npm test", NOW, false)
            .unwrap();
        assert!(!m.on_withdraw("c"));
        assert_eq!(m.state_of("c"), Some(State::Running("once".into())));
    }

    #[test]
    fn unknown_ids_change_nothing() {
        let mut m = Machine::default();
        assert_eq!(m.decide("zz", "once", NOW), Err(DecideError::Unknown));
        assert_eq!(m.on_run_approved("zz", &tmp(), "x", NOW, false), None);
        assert!(!m.on_withdraw("zz"));
        assert!(m.tick(LATER).is_empty());
        assert!(!m.knows("zz"));
        assert!(m.view("zz").is_none());
    }

    #[test]
    fn closing_the_tab_withdraws_what_waited_on_it() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "once", NOW).unwrap();
        assert_eq!(m.on_tab_closed(7), vec!["a".to_owned()]);
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
        assert!(m.on_tab_closed(7).is_empty());
    }

    #[test]
    fn run_without_a_bound_tab_is_refused() {
        let mut m = Machine::default();
        assert!(matches!(
            m.on_propose(pin("a")),
            ProposeOutcome::Accepted { .. }
        ));
        m.decide("a", "once", NOW).unwrap();
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);
    }

    #[test]
    fn a_refused_folder_or_command_leaves_nothing_runnable() {
        let mut m = Machine::default();
        let mut p = pin("a");
        p.folder = r"\\host\share".into();
        assert_eq!(m.on_propose(p), ProposeOutcome::Refused(Reason::BadFolder));
        assert_eq!(m.state_of("a"), Some(State::Denied));
        assert_eq!(m.decide("a", "once", NOW), Err(DecideError::WrongState));
        assert_eq!(m.on_run_approved("a", &tmp(), "npm test", NOW, false), None);

        for bad in [
            "",
            "   ",
            "a\r\nb",
            "a\u{1b}[2Jb",
            "a\u{202E}b",
            "a\u{200B}b",
            &"x".repeat(5000),
        ] {
            assert!(m.on_timed_run("t", &tmp(), bad, "x", false).is_none());
            let mut p = pin("c");
            p.command = bad.to_owned();
            let mut m = Machine::default();
            assert_eq!(m.on_propose(p), ProposeOutcome::Refused(Reason::BadCommand));
        }
        // A refused id is known: a later RunApproved with it is no timed run.
        assert!(m.knows("a"));
        assert!(m
            .on_timed_run("a", &tmp(), "npm test", "x", false)
            .is_none());
    }

    #[test]
    fn a_control_character_is_refused_at_every_way_in() {
        for c in ['\n', '\r', '\u{1b}', '\u{3}', '\0', '\u{7f}', '\u{85}'] {
            let bad = format!("npm test{c}npm publish");
            assert_eq!(check_command(&bad), Err(Reason::BadCommand), "{c:?}");
            let mut m = Machine::default();
            let mut p = pin("a");
            p.command = bad.clone();
            assert_eq!(m.on_propose(p), ProposeOutcome::Refused(Reason::BadCommand));
            // Nothing of it can be approved or run.
            m.bind_tab("a", 7);
            assert_eq!(m.decide("a", "once", NOW), Err(DecideError::WrongState));
            assert_eq!(m.on_run_approved("a", &tmp(), &bad, NOW, false), None);
            assert!(m.on_timed_run("t", &tmp(), &bad, "x", false).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_that_a_unix_shell_would_change_is_refused() {
        let long = "a".repeat(MAX_UNIX_LINE_BYTES);
        // Two bytes each: the limit counts bytes, as the terminal does.
        let wide = "\u{e9}".repeat(512);
        for bad in [
            "ls appro\t",
            "!!",
            "echo !!",
            "echo !$",
            "true !rm",
            "echo '!ls'",
            "echo \"done!\"",
            "git commit -m 'feat!: x'",
            "echo !?abc",
            "echo !-1",
            "^ls^rm",
            "echo '\u{65e5} \u{2014}'",
            "echo a\u{a0}b",
            "  ^ls^rm",
            &format!("{long}a"),
            &wide,
        ] {
            assert_eq!(check_command(bad), Err(Reason::BadCommand), "{bad:?}");
            let mut m = Machine::default();
            let mut p = pin("a");
            p.command = bad.to_owned();
            assert_eq!(m.on_propose(p), ProposeOutcome::Refused(Reason::BadCommand));
            assert!(m.on_timed_run("t", &tmp(), bad, "x", false).is_none());
        }
        for good in [
            "! grep -q x file",
            "[ ! -f x ] && touch x",
            "test a != b",
            "echo done !",
            "echo $!",
            "ls !(a)",
            "grep '^ab' file",
            "printf 'approve-%s\\n' 626",
            &long,
        ] {
            assert_eq!(check_command(good), Ok(()), "{good:?}");
        }
    }

    /// One table with the Agent, which asks the same rule before it proposes.
    #[cfg(unix)]
    #[test]
    fn the_shared_table_of_lines_that_a_shell_would_change() {
        #[derive(serde::Deserialize)]
        struct Line {
            unit: String,
            times: usize,
            refused: Option<String>,
        }
        let table: Vec<Line> =
            serde_json::from_str(include_str!("../../agent/tests/unix-line-cases.json")).unwrap();
        assert!(table.len() > 20);
        for case in table {
            let line = case.unit.repeat(case.times);
            let want = match case.refused {
                Some(_) => Err(Reason::BadCommand),
                None => Ok(()),
            };
            assert_eq!(check_command(&line), want, "{line:?}");
        }
    }

    #[test]
    fn the_bar_shows_the_very_text_that_is_handed_out() {
        #[cfg(windows)]
        let odd = "echo \u{e9}\u{a0}\u{430} \u{1F600}";
        // A Unix build types ASCII only.
        #[cfg(unix)]
        let odd = "echo '~^{}' \\ `x` $y";
        for text in [
            "  git   status  ",
            odd,
            &format!("echo {}", "x".repeat(900)),
        ] {
            let mut m = Machine::default();
            let mut p = pin("a");
            p.command = text.to_owned();
            m.on_propose(p);
            m.bind_tab("a", 7);
            assert_eq!(m.view("a").unwrap().command, text);
            m.decide("a", "once", NOW).unwrap();
            assert_eq!(
                m.on_run_approved("a", &tmp(), text, NOW, false),
                Some((7, text.to_owned()))
            );
        }
    }

    #[test]
    fn a_duplicate_id_is_ignored() {
        let mut m = Machine::default();
        proposed(&mut m, "a");
        m.decide("a", "deny", NOW).unwrap();
        assert_eq!(m.on_propose(pin("a")), ProposeOutcome::Duplicate);
        assert_eq!(m.state_of("a"), Some(State::Denied));
    }

    #[test]
    fn too_many_open_proposals_are_refused() {
        let mut m = Machine::default();
        for i in 0..MAX_OPEN {
            proposed(&mut m, &format!("p{i}"));
        }
        assert_eq!(
            m.on_propose(pin("late")),
            ProposeOutcome::Refused(Reason::TooMany)
        );
    }

    #[test]
    fn spawn_failure_denies() {
        let mut m = Machine::default();
        m.on_propose(pin("a"));
        assert!(m.on_spawn_failed("a"));
        assert_eq!(m.state_of("a"), Some(State::Denied));
        assert!(!m.on_spawn_failed("a"));
    }

    #[test]
    fn timed_run_opens_for_unknown_ids_only() {
        let mut m = Machine::default();
        let f = m
            .on_timed_run("t1", &tmp(), "npm test", "Run tests", false)
            .unwrap();
        assert_eq!(f, PathBuf::from(tmp()));
        m.bind_tab("t1", 3);
        let v = m.view("t1").unwrap();
        assert_eq!(v.state, "running");
        assert_eq!(v.choice.as_deref(), Some("timed"));
        assert_eq!(v.label.as_deref(), Some("Run tests"));
        // The same id again is not a second run, and never runs via the
        // proposal path either.
        assert!(m
            .on_timed_run("t1", &tmp(), "npm test", "x", false)
            .is_none());
        assert_eq!(
            m.on_run_approved("t1", &tmp(), "npm test", NOW, false),
            None
        );
    }

    #[test]
    fn timed_run_checks_folder_and_command() {
        let mut m = Machine::default();
        assert!(m.on_timed_run("a", r"\\h\s", "ls", "l", false).is_none());
        assert!(m.on_timed_run("b", r"\\?\C:\x", "ls", "l", false).is_none());
        assert!(m
            .on_timed_run("c", r"C:\no\such\folder\here", "ls", "l", false)
            .is_none());
        assert!(m
            .on_timed_run("d", &tmp(), "ls\r\nrm x", "l", false)
            .is_none());
        assert!(m.on_timed_run("e", &tmp(), "", "l", false).is_none());
        // A refused timed run leaves no entry, so the id stays unknown.
        assert!(!m.knows("a"));
    }

    #[test]
    fn a_pruned_id_never_becomes_a_timed_run() {
        let mut m = Machine::default();
        for i in 0..(MAX_ENTRIES + 20) {
            let id = format!("t{i}");
            assert!(m.on_timed_run(&id, &tmp(), "ls", "l", false).is_some());
        }
        assert!(m.entries.len() <= MAX_ENTRIES);
        assert!(m.view("t0").is_none());
        assert!(m.knows("t0"));
        assert!(m.on_timed_run("t0", &tmp(), "ls", "l", false).is_none());
    }

    #[test]
    fn the_view_has_words_and_choices() {
        let mut m = Machine::default();
        let mut p = pin("a");
        p.recipe = Some(RecipeRef {
            name: "n".into(),
            title: "Run the tests".into(),
        });
        p.choices = vec!["once".into(), "bogus".into(), "7d".into()];
        m.on_propose(p);
        let v = m.view("a").unwrap();
        assert_eq!(v.sender_words, "a connected app");
        assert_eq!(v.recipe_title.as_deref(), Some("Run the tests"));
        assert_eq!(v.choices, vec!["once", "7d"]);
        assert_eq!(v.state, "proposed");
        assert_eq!(sender_words("agent"), "your agent key");
        assert_eq!(sender_words("x"), "an unknown sender");
    }

    #[test]
    fn decide_and_send_writes_one_decision_frame() {
        let a = Approvals::default();
        {
            let mut m = a.0.lock().unwrap();
            m.on_propose(pin("a"));
            m.bind_tab("a", 1);
        }
        let mut out: Vec<u8> = Vec::new();
        decide_and_send(&a, "a", "1d", NOW, &mut out).unwrap();
        let got = pipe::read_frame(&mut std::io::Cursor::new(out)).unwrap();
        assert_eq!(
            got,
            Message::Decision {
                id: "a".into(),
                choice: "1d".into()
            }
        );
        // A second call sends nothing.
        let mut out2: Vec<u8> = Vec::new();
        assert!(decide_and_send(&a, "a", "once", NOW, &mut out2).is_err());
        assert!(out2.is_empty());
    }

    /// The same over the Unix transport.
    #[cfg(unix)]
    mod over_the_unix_pipe {
        use super::*;
        use pipe::unix::{connect_client, OnConnected, OnRefused, Server};
        use pipe::{read_frame, write_frame};
        use std::sync::{mpsc, Arc};
        use std::time::Duration;

        #[test]
        fn a_propose_comes_back_as_the_decision() {
            // The folder is what Windows calls the pipe's name.
            let dir = std::env::temp_dir().join(format!("ap{}", std::process::id()));
            let name = dir.to_str().unwrap().to_owned();
            let me = std::env::current_exe().unwrap();
            let server = Server::bind(&name, &me).unwrap();
            let (tx, rx) = mpsc::channel();
            let propose = Message::Propose {
                id: "p1".into(),
                sender_name: "Lab".into(),
                sender_kind: "agent".into(),
                folder: tmp(),
                command: "npm test".into(),
                recipe: None,
                choices: vec!["once".into(), "deny".into()],
                expires_at_ms: u64::MAX,
                return_result: false,
            };
            let on_connected: OnConnected = Arc::new(move |stream| {
                let tx = tx.clone();
                let sent = propose.clone();
                std::thread::spawn(move || {
                    write_frame(&mut &*stream, &sent).unwrap();
                    let _ = tx.send(read_frame(&mut &*stream));
                });
            });
            let on_refused: OnRefused = Arc::new(|_| {});
            std::thread::spawn(move || server.serve(on_connected, on_refused));

            let client = connect_client(&name, &me).unwrap();
            let approvals = Approvals::default();
            let Message::Propose {
                id,
                folder,
                command,
                choices,
                expires_at_ms,
                ..
            } = read_frame(&mut &*client).unwrap()
            else {
                panic!("expected a propose");
            };
            {
                let mut m = approvals.0.lock().unwrap();
                let mut p = pin(&id);
                (p.folder, p.command) = (folder, command);
                (p.choices, p.expires_at_ms) = (choices, expires_at_ms);
                assert!(matches!(m.on_propose(p), ProposeOutcome::Accepted { .. }));
                m.bind_tab(&id, 1);
            }
            decide_and_send(&approvals, &id, "once", NOW, &mut &*client).unwrap();
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(
                got,
                Message::Decision {
                    id: "p1".into(),
                    choice: "once".into()
                }
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[cfg(windows)]
    mod over_the_pipe {
        use super::*;
        use pipe::win::{connect_client, Server};
        use pipe::{read_frame, write_frame};
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::mpsc;
        use std::sync::Arc;
        use std::time::Duration;

        static N: AtomicU32 = AtomicU32::new(0);

        /// The Agent side sends a Propose; the Terminal side (this test's
        /// client) feeds it to the machine and answers through
        /// `decide_and_send`. The server must see the Decision.
        #[test]
        fn a_propose_comes_back_as_the_decision() {
            let name = format!(
                r"\\.\pipe\626labs-terminal-approval-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            );
            let me = std::env::current_exe().unwrap();
            let server = Server::bind(&name, &me).unwrap();
            let (tx, rx) = mpsc::channel();
            let propose = Message::Propose {
                id: "p1".into(),
                sender_name: "Lab".into(),
                sender_kind: "agent".into(),
                folder: tmp(),
                command: "npm test".into(),
                recipe: None,
                choices: vec!["once".into(), "deny".into()],
                expires_at_ms: u64::MAX,
                return_result: false,
            };
            let sent = propose.clone();
            let on_connected: pipe::win::OnConnected = Arc::new(move |stream| {
                let tx = tx.clone();
                let sent = sent.clone();
                std::thread::spawn(move || {
                    write_frame(&mut &*stream, &sent).unwrap();
                    let _ = tx.send(read_frame(&mut &*stream));
                });
            });
            let on_refused: pipe::win::OnRefused = Arc::new(|_| {});
            std::thread::spawn(move || server.serve(on_connected, on_refused));

            let client = connect_client(&name, &me).unwrap();
            let approvals = Approvals::default();
            let Message::Propose {
                id,
                sender_name,
                sender_kind,
                folder,
                command,
                recipe,
                choices,
                expires_at_ms,
                return_result,
            } = read_frame(&mut &*client).unwrap()
            else {
                panic!("expected a propose");
            };
            {
                let mut m = approvals.0.lock().unwrap();
                let out = m.on_propose(ProposeIn {
                    id: id.clone(),
                    sender_name,
                    sender_kind,
                    folder,
                    command,
                    recipe,
                    choices,
                    expires_at_ms,
                    return_result,
                });
                assert!(matches!(out, ProposeOutcome::Accepted { .. }));
                m.bind_tab(&id, 1);
            }
            decide_and_send(&approvals, &id, "once", NOW, &mut &*client).unwrap();
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(
                got,
                Message::Decision {
                    id: "p1".into(),
                    choice: "once".into()
                }
            );
            // A choice that was not offered writes nothing.
            assert!(decide_and_send(&approvals, "p1", "once", NOW, &mut &*client).is_err());
        }
    }
}
