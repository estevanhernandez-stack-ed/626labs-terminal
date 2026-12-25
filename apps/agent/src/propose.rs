//! proposeCommand and runRecipe (build plan item 7): a remote sender asks to
//! run one command on this machine, and a person at this machine decides in
//! the Terminal's approval bar.
//!
//! # Order of checks
//!
//! 1. The stamped sender kind is in the policy, then the action is on for it
//!    (`Actions::run`). Nothing below can widen that.
//! 2. The arguments, before anything else is read or started:
//!    - proposeCommand takes exactly `path` and `command`. The path goes
//!      through the policy's path checks and must be inside an allowed
//!      folder: a folder outside is refused with no prompt. The command is
//!      1 to 2000 characters, one line, no control characters and none
//!      that are invisible or change the order of the text on screen.
//!    - runRecipe takes `name` and optionally `params` (a map of text). The
//!      recipe must exist in recipes.json and render with the params. Its
//!      folder is the recipe's own, checked against the policy now. A path
//!      from the Lab is never used for a recipe.
//! 3. The flow ([`Actions::propose`]): a live timed approval for the same
//!    key runs the command with no prompt. Otherwise the Terminal gets a
//!    Propose with a deadline 70 s from receipt, the person answers there,
//!    and the Agent sends RunApproved with the same folder and command
//!    strings as the Propose, which the Terminal compares exactly.
//!
//! # Deadline
//!
//! The Lab's lease is 90 s from the claim. The poll takes up to 3 s, the
//! wait is 70 s and the report back up to 5 s, so the answer lands inside
//! the lease ([`PROPOSAL_WAIT`], with a compile-time check).
//!
//! A paired phone may answer too, with once or deny (`phone_answer.rs`). Its
//! answer goes in the same slot as the bar's, and the first one wins. The
//! Terminal then gets a PhoneDecision before the RunApproved.
//!
//! # What is never sent or logged
//!
//! No command output goes back to the Lab, with one exception: a recipe
//! whose `returnResult` the person turned on in the Recipes window. Its run
//! is registered with `run_result.rs` just before the RunApproved goes out;
//! a run that is not registered there can never report. proposeCommand has
//! no such flag. The log gets the kind and the ids only: never a command, a
//! folder or a label.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pipe::{Message, RecipeRef};
use serde_json::Value;

use crate::actions::{answered, display_text, plain_path, refused, sender_words, Actions};
use crate::activity_log::{ActivityLog, CommandId, Event, Outcome};
use crate::approval::{RateLimit, LAB_LEASE};
use crate::approval_history;
use crate::connection::{Command, Reply};
use crate::missed;
use crate::phone_answer::{self, PhoneAnswers};
use crate::pipe_hub::{Terminal, PHONE_DENY, PHONE_ONCE};
use crate::policy::{PathKind, Placed, Refusal};
use crate::recipes::{self, Recipe};
use crate::run_result::RunResults;
use crate::timed::{self, GrantError, GrantRequest, KeyBody};

/// How long a proposal waits for the person, counted from receipt.
pub const PROPOSAL_WAIT: Duration = Duration::from_secs(70);
/// The most time spent starting the Terminal, inside [`PROPOSAL_WAIT`].
pub const ENSURE_WAIT: Duration = Duration::from_secs(10);
/// The Agent's poll interval, and the time reserved to report the answer.
pub const POLL_SECS: u64 = 3;
pub const REPORT_SECS: u64 = 5;
// Fetch, wait and report must end inside the Lab's 90 s lease.
const _: () = assert!(POLL_SECS + PROPOSAL_WAIT.as_secs() + REPORT_SECS < LAB_LEASE.as_secs());

/// Longest command, in characters (the Lab's limit; recipes use it too).
pub const MAX_COMMAND_CHARS: usize = 2000;
const MAX_PARAM_VALUE_CHARS: usize = recipes::MAX_TEXT_VALUE_CHARS;

const OUTSIDE_FOLDER: &str = "That folder is not an allowed folder on this machine.";
const TERMINAL_DID_NOT_START: &str = "The 626 Labs Terminal did not start.";

/// What the command flow needs besides the policy and the desktop.
pub struct Proposals {
    home: PathBuf,
    terminal: Arc<dyn Terminal>,
    machine_id: Box<dyn Fn() -> String + Send + Sync>,
    log: Option<Arc<ActivityLog>>,
    wait: Duration,
    limit: RateLimit,
    /// One proposal waits at a time. Commands run on their own threads, so a
    /// second one that needs a prompt is refused, not queued.
    turn: Mutex<()>,
    /// Without it no recipe's result is asked for or sent.
    results: Option<Arc<RunResults>>,
    /// Without it only the bar can answer.
    phones: Option<Arc<PhoneAnswers>>,
}

impl Proposals {
    pub fn new(home: PathBuf, terminal: Arc<dyn Terminal>, log: Option<Arc<ActivityLog>>) -> Self {
        let for_id = home.clone();
        Self {
            home,
            terminal,
            machine_id: Box::new(move || {
                crate::enrollment::load_machine(&for_id)
                    .map(|m| m.machine_id)
                    .unwrap_or_default()
            }),
            log,
            wait: PROPOSAL_WAIT,
            limit: RateLimit::default(),
            turn: Mutex::new(()),
            results: None,
            phones: None,
        }
    }

    /// Lets paired phones answer.
    pub fn with_phones(mut self, phones: Arc<PhoneAnswers>) -> Self {
        self.phones = Some(phones);
        self
    }

    /// Lets a recipe with `returnResult` send its result back.
    pub fn with_results(mut self, results: Arc<RunResults>) -> Self {
        self.results = Some(results);
        self
    }

    /// Where the result of `plan` goes. `None` unless it is a recipe with
    /// the flag on; a proposeCommand has no recipe.
    fn results_for(&self, plan: &Plan) -> Option<&Arc<RunResults>> {
        let (recipe, _) = plan.recipe.as_ref()?;
        self.results.as_ref().filter(|_| recipe.return_result)
    }

    /// Sends the RunApproved. A run that returns its result is registered
    /// first, so a fast finish is not lost.
    fn run_approved(&self, id: &str, plan: &Plan) -> bool {
        let results = self.results_for(plan);
        if let Some(r) = results {
            r.expect(id);
        }
        let sent = self.terminal.send(&Message::RunApproved {
            id: id.to_owned(),
            folder: plan.folder.clone(),
            command: plan.command.clone(),
            label: plan.label.clone(),
            return_result: results.is_some(),
        });
        if let (Some(r), false) = (results, sent) {
            r.forget(id);
        }
        sent
    }

    /// The machine id for timed keys, read at each command. Tests set it.
    pub fn with_machine_id(mut self, f: impl Fn() -> String + Send + Sync + 'static) -> Self {
        self.machine_id = Box::new(f);
        self
    }

    /// A shorter wait, for tests.
    pub fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait.min(PROPOSAL_WAIT);
        self
    }

    /// A different cap on prompts, for tests.
    pub fn with_limit(mut self, limit: RateLimit) -> Self {
        self.limit = limit;
        self
    }

    fn record(&self, event: Event) {
        if let Some(log) = &self.log {
            log.record(&event);
        }
    }
}

/// What the flow runs, once the arguments have passed.
struct Plan {
    /// The resolved folder, as text. Used for the key, the Propose and the
    /// RunApproved: one string, so they cannot differ.
    folder: String,
    /// The exact text to run (for a recipe, the rendered command).
    command: String,
    label: String,
    recipe: Option<(Recipe, BTreeMap<String, String>)>,
}

fn command_text_ok(command: &str) -> Result<(), &'static str> {
    let n = command.chars().count();
    if n == 0 || command.trim().is_empty() {
        return Err("proposeCommand needs args.command");
    }
    if n > MAX_COMMAND_CHARS {
        return Err("the command is over 2000 characters");
    }
    if recipes::has_bad_char(command) {
        return Err("the command must be one line with no control characters");
    }
    if pipe::text::has_hidden(command) {
        return Err("the command has an invisible or text-direction character");
    }
    // The Terminal refuses such a line with a bare deny. Here the sender
    // learns why.
    #[cfg(unix)]
    pipe::text::runs_as_shown(command).map_err(pipe::text::ShellChange::words)?;
    Ok(())
}

fn terminal_failed() -> Reply {
    Reply {
        outcome: Outcome::Failed,
        response: TERMINAL_DID_NOT_START.to_owned(),
    }
}

fn rejected(text: &str) -> Reply {
    Reply {
        outcome: Outcome::Refused,
        response: text.to_owned(),
    }
}

/// The fixed word for the log.
fn choice_word(choice: &str) -> &'static str {
    match choice {
        "once" => "once",
        "1d" => "1d",
        "7d" => "7d",
        "30d" => "30d",
        "deny" => "deny",
        PHONE_ONCE => "oncePhone",
        PHONE_DENY => "denyPhone",
        _ => "noAnswer",
    }
}

impl Actions {
    pub(crate) fn propose_command(&self, c: &Command) -> Reply {
        let Some(obj) = c.args.as_object() else {
            return refused("proposeCommand needs args.path and args.command");
        };
        if obj.keys().any(|k| k != "path" && k != "command") {
            return refused("proposeCommand takes only path and command");
        }
        let (Some(path), Some(command)) = (
            obj.get("path").and_then(Value::as_str),
            obj.get("command").and_then(Value::as_str),
        ) else {
            return refused("proposeCommand needs args.path and args.command");
        };
        let folder = {
            let policy = self.policy.read().unwrap();
            // place_path resolves the allowed folders too, as openTerminal
            // does, so a short (8.3) name or a junction still matches.
            match policy.policy().place_path(path, PathKind::Folder) {
                Ok(Placed::Inside(p)) => plain_path(&p).display().to_string(),
                Ok(Placed::Outside(_)) => return rejected(OUTSIDE_FOLDER),
                // Never a folder prompt: this action cannot widen the
                // allowed folders.
                Err(Refusal::OutsideAllowedFolders | Refusal::ResolvesOutside) => {
                    return rejected(OUTSIDE_FOLDER);
                }
                Err(r) => return refused(r.reason()),
            }
        };
        if let Err(why) = command_text_ok(command) {
            return refused(why);
        }
        self.propose(
            c,
            Plan {
                folder,
                command: command.to_owned(),
                label: display_text(command, 80),
                recipe: None,
            },
        )
    }

    pub(crate) fn run_recipe(&self, c: &Command) -> Reply {
        let Some(obj) = c.args.as_object() else {
            return refused("runRecipe needs args.name");
        };
        if obj.keys().any(|k| k != "name" && k != "params") {
            return refused("runRecipe takes only name and params");
        }
        let Some(name) = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| recipes::recipe_name_ok(n))
        else {
            return refused("runRecipe needs args.name, a recipe name");
        };
        let mut params: BTreeMap<String, String> = BTreeMap::new();
        match obj.get("params") {
            None => {}
            Some(Value::Object(map)) => {
                if map.len() > recipes::MAX_PARAMS {
                    return refused("runRecipe takes at most 10 params");
                }
                for (k, v) in map {
                    let Some(text) = v.as_str() else {
                        return refused("runRecipe params must be a map of text");
                    };
                    if text.chars().count() > MAX_PARAM_VALUE_CHARS {
                        return refused("a param value is over 200 characters");
                    }
                    params.insert(k.clone(), text.to_owned());
                }
            }
            Some(_) => return refused("runRecipe params must be a map of text"),
        }
        let Some(proposals) = &self.proposals else {
            return refused("this Agent cannot run commands");
        };
        let view = recipes::load(&proposals.home);
        if view.damaged {
            return refused("recipes.json on this machine is damaged");
        }
        let Some(recipe) = view.recipes.into_iter().find(|r| r.name == name) else {
            return refused("this machine has no recipe with that name");
        };
        let command = match recipes::render(&recipe, &params) {
            Ok(text) => text,
            Err(why) => return refused(why.words()),
        };
        // The recipe's own folder, checked against the policy now. The Lab
        // sends no path for a recipe, and none would be used.
        let folder = {
            let policy = self.policy.read().unwrap();
            match recipes::check_folder(policy.policy(), &recipe.folder) {
                Ok(f) => f,
                Err(reason) => return refused(reason),
            }
        };
        let label = display_text(&recipe.title, 80);
        self.propose(
            c,
            Plan {
                folder,
                command,
                label,
                recipe: Some((recipe, params)),
            },
        )
    }

    /// The flow. See the module comment for the order.
    fn propose(&self, c: &Command, plan: Plan) -> Reply {
        let Some(pr) = &self.proposals else {
            return refused("this Agent cannot run commands");
        };
        let received = Instant::now();
        let deadline = received + pr.wait;
        let expires_at_ms = timed::now_ms() + pr.wait.as_millis() as u64;

        // a. The key. No sender id or machine id means no key: always a
        // prompt, "once" only.
        let machine_id = (pr.machine_id)();
        let recipe_hash = plan.recipe.as_ref().map(|(r, _)| recipes::hash(r));
        let body = match (&plan.recipe, &recipe_hash) {
            (Some((_, params)), Some(hash)) => KeyBody::Recipe { hash, params },
            _ => KeyBody::Command(&plan.command),
        };
        let key = timed::key(
            &body,
            &plan.folder,
            &c.sender_kind,
            &c.sender_id,
            &machine_id,
        );
        let subject = body.subject();
        let recipe_ref = plan.recipe.as_ref().map(|(r, _)| r);
        let offered: Vec<String> = if key.is_some() {
            timed::offered_choices(subject, recipe_ref, &plan.command)
        } else {
            vec!["once".to_owned()]
        };

        // b. A live timed approval runs with no prompt.
        if let Some(entry) = key
            .as_deref()
            .and_then(|k| timed::find(&pr.home, k, timed::now_ms()))
        {
            if !self.terminal_ready(pr, deadline) {
                return terminal_failed();
            }
            if !pr.run_approved(&c.id, &plan) {
                return terminal_failed();
            }
            let left = timed::days_left(entry.expires_at_ms, timed::now_ms());
            let _ = self.desktop.notify(
                &format!("From {}", sender_words(c)),
                &timed::run_toast_text(&plan.label, left),
            );
            pr.record(Event::TimedRun(CommandId::new(&entry.id)));
            return answered(&format!(
                "Ran under your approval in a new tab, {}.",
                timed::days_left_words(left)
            ));
        }

        // c. A prompt. One at a time, and capped per sender kind.
        let Ok(_turn) = pr.turn.try_lock() else {
            return refused("another approval is already waiting at this machine");
        };
        if !pr.limit.admit(&c.sender_kind, Instant::now()) {
            return refused(
                "too many approval requests from this sender kind; try again in a minute",
            );
        }
        if !self.terminal_ready(pr, deadline) {
            return terminal_failed();
        }
        let sender_name = match display_text(&c.sender_name, 60) {
            n if n.is_empty() => "unknown sender".to_owned(),
            n => n,
        };
        // Registered before the Propose goes out, so a fast answer is kept.
        pr.terminal.expect(&c.id);
        let proposed = pr.terminal.send(&Message::Propose {
            id: c.id.clone(),
            sender_name: sender_name.clone(),
            sender_kind: c.sender_kind.clone(),
            folder: plan.folder.clone(),
            command: plan.command.clone(),
            recipe: plan.recipe.as_ref().map(|(r, _)| RecipeRef {
                name: r.name.clone(),
                title: display_text(&r.title, 80),
            }),
            choices: offered.clone(),
            expires_at_ms,
            return_result: pr.results_for(&plan).is_some(),
        });
        if !proposed {
            // Ends the registration; nothing waits for an answer.
            pr.terminal.wait_decision(&c.id, Instant::now());
            return terminal_failed();
        }
        // Phones may answer until the wait ends.
        let phones = pr.phones.as_ref().and_then(|p| {
            let (terminal, id) = (Arc::clone(&pr.terminal), c.id.clone());
            p.offer(
                phone_answer::Request {
                    command_id: c.id.clone(),
                    sender_kind: c.sender_kind.clone(),
                    sender_name,
                    folder: plan.folder.clone(),
                    command: plan.command.clone(),
                    recipe_hash: recipe_hash.clone().unwrap_or_default(),
                    recipe_title: recipe_ref
                        .map(|r| display_text(&r.title, 80))
                        .unwrap_or_default(),
                    sends_output: pr.results_for(&plan).is_some(),
                    admin: recipe_ref.is_some_and(|r| r.admin),
                    expires_at_ms,
                },
                deadline,
                Box::new(move |once| terminal.phone_decision(&id, once)),
            )
        });
        let got = pr.terminal.wait_decision(&c.id, deadline);
        drop(phones);
        // An answer after the deadline is ignored.
        let answer = got.filter(|_| Instant::now() <= deadline);
        let log_choice = |word: &'static str| {
            pr.record(Event::Approval(c.kind, CommandId::new(&c.id), word));
        };

        // f. No answer in time.
        let Some(choice) = answer else {
            pr.terminal.send(&Message::Withdraw { id: c.id.clone() });
            log_choice("noAnswer");
            self.record_missed(
                missed::Entry {
                    command_id: c.id.clone(),
                    kind: missed::APPROVAL.to_owned(),
                    sender: sender_words(c),
                    at_ms: missed::now_ms(),
                    question: String::new(),
                    options: Vec::new(),
                    action: c.name.clone(),
                    repo: approval_history::repo_name(
                        std::path::Path::new(&plan.folder),
                        PathKind::Folder,
                    ),
                    state: missed::MISSED.to_owned(),
                },
                None,
            );
            return rejected("No answer on the machine.");
        };

        // A phone answered. The bar closes before anything runs.
        if choice == PHONE_ONCE || choice == PHONE_DENY {
            log_choice(choice_word(&choice));
            let once = choice == PHONE_ONCE;
            pr.terminal.send(&Message::PhoneDecision {
                id: c.id.clone(),
                choice: if once { "once" } else { "deny" }.to_owned(),
            });
            if !once {
                return rejected("Denied on your phone.");
            }
            if !pr.run_approved(&c.id, &plan) {
                return terminal_failed();
            }
            return answered("Approved on your phone; started in a new tab.");
        }

        // e. Deny, and any choice this proposal did not offer.
        if choice == "deny" || !offered.contains(&choice) {
            log_choice("deny");
            return rejected("Denied on the machine.");
        }

        // d. Once, or a timed choice.
        let mut note = "";
        if choice != "once" {
            let grant = key.as_deref().map(|k| {
                timed::grant(
                    &pr.home,
                    &GrantRequest {
                        subject,
                        recipe: recipe_ref,
                        command: &plan.command,
                        key: k,
                        label: &plan.label,
                        folder: &plan.folder,
                        sender_kind: &c.sender_kind,
                        sender_name: &display_text(&c.sender_name, 60),
                        choice: &choice,
                    },
                    timed::now_ms(),
                )
            });
            match grant {
                Some(Ok(entry)) => pr.record(Event::TimedGranted(CommandId::new(&entry.id))),
                // The person approved this run; only the timed part failed.
                Some(Err(e)) => note = grant_note(e),
                None => note = " The timed approval could not be saved.",
            }
        }
        log_choice(choice_word(&choice));
        if !pr.run_approved(&c.id, &plan) {
            return terminal_failed();
        }
        answered(&format!(
            "Approved on the machine; started in a new tab.{note}"
        ))
    }

    /// A Terminal is connected, started if needed, inside the deadline.
    fn terminal_ready(&self, pr: &Proposals, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        !left.is_zero() && pr.terminal.ensure(left.min(ENSURE_WAIT))
    }
}

fn grant_note(e: GrantError) -> &'static str {
    match e {
        GrantError::Full => " The timed approval was not saved: 100 are in use.",
        _ => " The timed approval could not be saved.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Desktop;
    use crate::activity_log::CommandKind;
    use crate::approval;
    use crate::missed::Missed;
    use crate::phone_answer::fake;
    use crate::policy::{Loaded, Policy};
    use serde_json::json;
    use std::collections::VecDeque;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::RwLock;

    /// What the fake Terminal does when the flow waits for a decision.
    enum Script {
        Choice(&'static str),
        /// Nothing comes before the deadline.
        Silence,
        /// An answer comes after the deadline.
        Late(&'static str),
        /// The person does nothing at the bar; a phone may answer.
        Phone,
    }

    struct FakeTerminal {
        starts: AtomicBool,
        sent: Mutex<Vec<Message>>,
        script: Mutex<VecDeque<Script>>,
        ensures: Mutex<usize>,
        by_phone: Mutex<Option<bool>>,
    }

    impl FakeTerminal {
        fn new(starts: bool) -> Arc<Self> {
            Arc::new(Self {
                starts: AtomicBool::new(starts),
                sent: Mutex::new(Vec::new()),
                script: Mutex::new(VecDeque::new()),
                ensures: Mutex::new(0),
                by_phone: Mutex::new(None),
            })
        }
        fn then(&self, s: Script) {
            self.script.lock().unwrap().push_back(s);
        }
        fn sent(&self) -> Vec<Message> {
            self.sent.lock().unwrap().clone()
        }
        fn clear(&self) {
            self.sent.lock().unwrap().clear();
        }
    }

    impl Terminal for FakeTerminal {
        fn ensure(&self, _wait: Duration) -> bool {
            *self.ensures.lock().unwrap() += 1;
            self.starts.load(Ordering::SeqCst)
        }
        fn send(&self, msg: &Message) -> bool {
            self.sent.lock().unwrap().push(msg.clone());
            true
        }
        fn expect(&self, _id: &str) {}
        fn phone_decision(&self, _id: &str, once: bool) -> bool {
            self.by_phone.lock().unwrap().replace(once).is_none()
        }
        fn wait_decision(&self, _id: &str, deadline: Instant) -> Option<String> {
            let step = self.script.lock().unwrap().pop_front();
            match step {
                Some(Script::Choice(c)) => Some(c.to_owned()),
                Some(Script::Silence) => {
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    None
                }
                Some(Script::Late(c)) => {
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    std::thread::sleep(Duration::from_millis(20));
                    Some(c.to_owned())
                }
                Some(Script::Phone) => {
                    while Instant::now() < deadline {
                        if let Some(once) = *self.by_phone.lock().unwrap() {
                            let word = if once { PHONE_ONCE } else { PHONE_DENY };
                            return Some(word.to_owned());
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    None
                }
                // A call with nothing scripted means the flow prompted when
                // the test said it must not.
                None => panic!("the flow asked the Terminal for a decision"),
            }
        }
    }

    #[derive(Default)]
    struct NullDesktop {
        notes: Mutex<Vec<String>>,
    }

    impl Desktop for NullDesktop {
        fn notify(&self, title: &str, body: &str) -> Result<(), String> {
            self.notes.lock().unwrap().push(format!("{title}|{body}"));
            Ok(())
        }
        fn ask(
            &self,
            _: &str,
            _: &str,
            _: &[String],
            _: Duration,
        ) -> Result<Option<String>, String> {
            panic!("the command flow never uses a toast question");
        }
        fn open_default(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn open_in_vscode(&self, _: &Path, _: Option<u32>) -> Result<(), String> {
            Ok(())
        }
        fn open_terminal(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn announce_report(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    struct Rig {
        _dir: tempfile::TempDir,
        home: PathBuf,
        app: PathBuf,
        outside: PathBuf,
        terminal: Arc<FakeTerminal>,
        desktop: Arc<NullDesktop>,
        missed: Arc<Missed>,
        actions: Actions,
        policy: Arc<RwLock<Loaded>>,
    }

    fn rig_with(starts: bool, edit: impl FnOnce(&mut Policy)) -> Rig {
        rig_and(starts, edit, |_, p| p.with_wait(Duration::from_millis(150)))
    }

    fn rig_and(
        starts: bool,
        edit: impl FnOnce(&mut Policy),
        more: impl FnOnce(&Path, Proposals) -> Proposals,
    ) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Projects");
        let app = root.join("app");
        let outside = dir.path().join("Secret");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let mut p = Policy::default_for(Path::new(r"C:\Users\someone"));
        p.allowed_folders = vec![root];
        edit(&mut p);
        let policy = Arc::new(RwLock::new(Loaded::Read(p)));
        let terminal = FakeTerminal::new(starts);
        let desktop = Arc::new(NullDesktop::default());
        let missed = Arc::new(Missed::new(home.clone()));
        let proposals = Proposals::new(home.clone(), terminal.clone(), None)
            .with_machine_id(|| "m_1".to_owned())
            .with_limit(RateLimit::new(100));
        let proposals = more(&home, proposals);
        let actions = Actions::new(Arc::clone(&policy), desktop.clone())
            .with_missed(Arc::clone(&missed))
            .with_proposals(proposals);
        Rig {
            _dir: dir,
            home,
            app,
            outside,
            terminal,
            desktop,
            missed,
            actions,
            policy,
        }
    }

    fn rig() -> Rig {
        rig_with(true, |_| {})
    }

    fn command(id: &str, name: &str, kind: &str, sender_id: &str, args: Value) -> Command {
        Command {
            id: id.into(),
            name: name.into(),
            kind: CommandKind::from_name(name),
            sender_kind: kind.into(),
            sender_name: "Claude Duet".into(),
            sender_id: sender_id.into(),
            args,
        }
    }

    fn propose_args(r: &Rig, text: &str) -> Value {
        json!({ "path": r.app.display().to_string(), "command": text })
    }

    fn run_cmd(r: &Rig, id: &str, text: &str) -> Reply {
        use crate::connection::Executor;
        r.actions.run(&command(
            id,
            "proposeCommand",
            "agent",
            "k1",
            propose_args(r, text),
        ))
    }

    fn resolved(p: &Path) -> String {
        plain_path(&fs::canonicalize(p).unwrap())
            .display()
            .to_string()
    }

    fn save_recipe(r: &Rig, recipe: Recipe) {
        let policy = r.policy.read().unwrap().policy().clone();
        recipes::save(&r.home, &[recipe], &policy).unwrap();
    }

    fn recipe(r: &Rig, command: &str, params: Vec<recipes::Param>) -> Recipe {
        Recipe {
            name: "build".into(),
            title: "Build it".into(),
            folder: r.app.display().to_string(),
            command: command.into(),
            params,
            admin: false,
            return_result: false,
        }
    }

    fn choice_param(name: &str) -> recipes::Param {
        recipes::Param {
            name: name.into(),
            kind: recipes::ParamKind::Choice,
            choices: Some(vec!["debug".into(), "release".into()]),
        }
    }

    fn text_param(name: &str) -> recipes::Param {
        recipes::Param {
            name: name.into(),
            kind: recipes::ParamKind::Text,
            choices: None,
        }
    }

    fn run_recipe_cmd(r: &Rig, id: &str, args: Value) -> Reply {
        use crate::connection::Executor;
        r.actions
            .run(&command(id, "runRecipe", "agent", "k1", args))
    }

    fn propose_of(m: &Message) -> (&String, &String, &Vec<String>, &u64, &Option<RecipeRef>) {
        match m {
            Message::Propose {
                folder,
                command,
                choices,
                expires_at_ms,
                recipe,
                ..
            } => (folder, command, choices, expires_at_ms, recipe),
            other => panic!("{other:?}"),
        }
    }

    /// Takes every result the moment it is complete.
    #[derive(Default)]
    struct Lab(Mutex<Vec<Value>>);
    impl crate::machine_call::MachineTransport for Lab {
        fn call(&self, _: &str, body: &Value) -> Result<(u16, Value), String> {
            self.0.lock().unwrap().push(body.clone());
            Ok((200, Value::Null))
        }
    }

    /// A rig whose flow can send results, the results, and a fake Lab.
    fn rig_with_results() -> (Rig, Arc<RunResults>, Arc<Lab>) {
        let mut r = rig();
        let results = Arc::new(RunResults::new(None));
        let pr = r.actions.proposals.take().unwrap();
        r.actions.proposals = Some(pr.with_results(Arc::clone(&results)));
        (r, results, Arc::new(Lab::default()))
    }

    /// How many results reach the Lab when the Terminal says that `id` ended.
    fn sent_for(id: &str, results: &Arc<RunResults>, lab: &Arc<Lab>) -> usize {
        lab.0.lock().unwrap().clear();
        let t = Arc::clone(lab) as Arc<dyn crate::machine_call::MachineTransport>;
        results.accepted(id, &t);
        results.finished(id, 0, "out");
        // One result comes at most. With none, give a busy machine time.
        let until = Instant::now() + Duration::from_millis(400);
        while lab.0.lock().unwrap().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(40));
        let n = lab.0.lock().unwrap().len();
        n
    }

    fn flags(sent: &[Message]) -> Vec<bool> {
        sent.iter()
            .filter_map(|m| match m {
                Message::Propose { return_result, .. }
                | Message::RunApproved { return_result, .. } => Some(*return_result),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_recipe_sends_its_result_only_when_it_opts_in() {
        let (r, results, lab) = rig_with_results();
        save_recipe(&r, recipe(&r, "npm test", vec![]));
        r.terminal.then(Script::Choice("7d"));
        run_recipe_cmd(&r, "c1", json!({ "name": "build" }));
        assert_eq!(flags(&r.terminal.sent()), [false, false]);
        assert_eq!(sent_for("c1", &results, &lab), 0);

        // On: the 7 days given before do not cover it, so it asks again.
        let mut on = recipe(&r, "npm test", vec![]);
        on.return_result = true;
        save_recipe(&r, on);
        r.terminal.clear();
        r.terminal.then(Script::Choice("7d"));
        let reply = run_recipe_cmd(&r, "c2", json!({ "name": "build" }));
        assert_eq!(reply.response, APPROVED);
        assert_eq!(flags(&r.terminal.sent()), [true, true]);
        assert_eq!(sent_for("c2", &results, &lab), 1);

        // Under that new timed approval it runs and reports, no prompt.
        r.terminal.clear();
        run_recipe_cmd(&r, "c3", json!({ "name": "build" }));
        assert_eq!(flags(&r.terminal.sent()), [true]);
        assert_eq!(sent_for("c3", &results, &lab), 1);

        // Off again: the first grant still holds, and nothing is sent.
        save_recipe(&r, recipe(&r, "npm test", vec![]));
        r.terminal.clear();
        run_recipe_cmd(&r, "c4", json!({ "name": "build" }));
        assert_eq!(flags(&r.terminal.sent()), [false]);
        assert_eq!(sent_for("c4", &results, &lab), 0);
    }

    #[test]
    fn a_propose_command_never_sends_a_result() {
        let (r, results, lab) = rig_with_results();
        r.terminal.then(Script::Choice("7d"));
        run_cmd(&r, "c1", "npm test");
        run_cmd(&r, "c2", "npm test");
        assert_eq!(flags(&r.terminal.sent()), [false, false, false]);
        assert_eq!(sent_for("c1", &results, &lab), 0);
        assert_eq!(sent_for("c2", &results, &lab), 0);
        // The sender cannot ask for it either.
        for (name, args) in [
            (
                "proposeCommand",
                json!({ "path": "C:\\x", "command": "ls", "returnResult": true }),
            ),
            (
                "runRecipe",
                json!({ "name": "build", "returnResult": true }),
            ),
        ] {
            use crate::connection::Executor;
            let reply = r.actions.run(&command("c3", name, "agent", "k1", args));
            assert_eq!(reply.outcome, Outcome::Refused);
        }
    }

    #[test]
    fn a_denied_recipe_sends_no_result() {
        let (r, results, lab) = rig_with_results();
        let mut on = recipe(&r, "npm test", vec![]);
        on.return_result = true;
        save_recipe(&r, on);
        r.terminal.then(Script::Choice("deny"));
        run_recipe_cmd(&r, "c1", json!({ "name": "build" }));
        assert_eq!(sent_for("c1", &results, &lab), 0);
    }

    const APPROVED: &str = "Approved on the machine; started in a new tab.";

    /// Two paired phones; p1 answers every request with `choice`.
    fn phone_rig(choice: &'static str) -> (Rig, Arc<fake::Lab>) {
        let lab = Arc::new(fake::Lab::new(move |put| {
            if put["phoneId"] != "p1" {
                return vec![];
            }
            let copy = fake::open_copy(put);
            vec![fake::answer(&copy, "p1", choice, &fake::signing_key(1))]
        }));
        let l2 = Arc::clone(&lab);
        let r = rig_and(
            true,
            |_| {},
            move |home, p| {
                p.with_wait(Duration::from_secs(5))
                    .with_phones(fake::answers(fake::phones(home), &l2))
            },
        );
        (r, lab)
    }

    #[test]
    fn a_phone_can_approve_once_and_the_bar_hears_it_before_the_run() {
        let (r, lab) = phone_rig("once");
        r.terminal.then(Script::Phone);
        let reply = run_cmd(&r, "c1", "git status");
        assert_eq!(reply.outcome, Outcome::Answered);
        assert_eq!(
            reply.response,
            "Approved on your phone; started in a new tab."
        );
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 3, "{sent:?}");
        let decision = Message::PhoneDecision {
            id: "c1".into(),
            choice: "once".into(),
        };
        assert_eq!(sent[1], decision);
        let Message::RunApproved {
            folder, command, ..
        } = &sent[2]
        else {
            panic!("{sent:?}");
        };
        // The phone saw the strings that run.
        let copy = fake::open_copy(&lab.bodies("phone_request_put")[0]);
        assert_eq!(
            (&copy["folder"], &copy["command"]),
            (&json!(folder), &json!(command))
        );
        assert_eq!(copy["senderName"], "Claude Duet");
        // Once is once: no timed approval was made.
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
        lab.wait_for_end();
    }

    #[test]
    fn a_phone_can_deny() {
        let (r, _lab) = phone_rig("deny");
        r.terminal.then(Script::Phone);
        let reply = run_cmd(&r, "c1", "git status");
        assert_eq!(reply.outcome, Outcome::Refused);
        assert_eq!(reply.response, "Denied on your phone.");
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(matches!(&sent[1], Message::PhoneDecision { choice, .. } if choice == "deny"));
    }

    #[test]
    fn an_answer_at_the_bar_ends_the_phones_wait() {
        let (r, lab) = phone_rig("30d");
        r.terminal.then(Script::Choice("once"));
        assert_eq!(run_cmd(&r, "c1", "git status").response, APPROVED);
        lab.wait_for_end();
        assert_eq!(*r.terminal.by_phone.lock().unwrap(), None);
    }

    #[test]
    fn admin_commands_and_flagged_recipes_never_reach_a_phone() {
        let (r, lab) = phone_rig("once");
        r.terminal.then(Script::Choice("deny"));
        run_cmd(&r, "c1", "sudo reboot");
        let mut flagged = recipe(&r, "cargo build", vec![]);
        flagged.admin = true;
        save_recipe(&r, flagged);
        r.terminal.then(Script::Choice("deny"));
        run_recipe_cmd(&r, "c2", json!({ "name": "build" }));
        // A copy would go out on its own thread: give one time to show.
        std::thread::sleep(Duration::from_millis(150));
        assert!(lab.calls.lock().unwrap().is_empty());
        // The same recipe without the flag does, with its hash.
        save_recipe(&r, recipe(&r, "cargo build", vec![]));
        r.terminal.then(Script::Phone);
        run_recipe_cmd(&r, "c3", json!({ "name": "build" }));
        let copy = fake::open_copy(&lab.bodies("phone_request_put")[0]);
        assert_eq!(copy["recipeHash"].as_str().unwrap().len(), 64);
        assert_eq!(copy["recipeTitle"], "Build it");
    }

    #[test]
    fn approve_once_runs_with_the_exact_strings_of_the_propose() {
        let r = rig();
        r.terminal.then(Script::Choice("once"));
        // Spaces inside and around the text stay exactly as sent.
        let text = "  git   status  ";
        let reply = run_cmd(&r, "c1", text);
        assert_eq!(reply.outcome, Outcome::Answered);
        assert_eq!(reply.response, APPROVED);
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        let (folder, command, choices, expires, recipe) = propose_of(&sent[0]);
        assert_eq!(*folder, resolved(&r.app));
        assert_eq!(command, text);
        assert_eq!(choices, &["once", "1d", "7d", "30d"]);
        assert!(recipe.is_none());
        assert!(*expires > timed::now_ms());
        match (&sent[0], &sent[1]) {
            (
                Message::Propose {
                    id,
                    sender_name,
                    sender_kind,
                    folder: pf,
                    command: pc,
                    ..
                },
                Message::RunApproved {
                    id: rid,
                    folder: rf,
                    command: rc,
                    label,
                    return_result,
                },
            ) => {
                assert_eq!(id, "c1");
                assert_eq!(rid, id);
                assert_eq!(sender_name, "Claude Duet");
                assert_eq!(sender_kind, "agent");
                assert_eq!(rf, pf);
                assert_eq!(rc, pc);
                assert_eq!(rc, text);
                assert!(!return_result);
                assert!(!label.is_empty());
            }
            other => panic!("{other:?}"),
        }
        // Once saves nothing.
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
    }

    #[test]
    fn approve_7d_then_the_same_proposal_runs_with_no_prompt() {
        let r = rig();
        r.terminal.then(Script::Choice("7d"));
        let first = run_cmd(&r, "c1", "npm test");
        assert_eq!(first.response, APPROVED);
        assert_eq!(timed::load(&r.home, timed::now_ms()).entries.len(), 1);
        r.terminal.clear();
        // Nothing is scripted: a prompt would panic.
        let second = run_cmd(&r, "c2", "npm test");
        assert_eq!(second.outcome, Outcome::Answered);
        assert!(
            second
                .response
                .starts_with("Ran under your approval in a new tab, ")
                && second.response.ends_with("days left."),
            "{}",
            second.response
        );
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        match &sent[0] {
            Message::RunApproved {
                id,
                folder,
                command,
                ..
            } => {
                assert_eq!(id, "c2");
                assert_eq!(*folder, resolved(&r.app));
                assert_eq!(command, "npm test");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(r.desktop.notes.lock().unwrap().len(), 1);
    }

    #[test]
    fn one_changed_character_or_sender_prompts_again() {
        let r = rig();
        r.terminal.then(Script::Choice("30d"));
        run_cmd(&r, "c1", "npm test");
        r.terminal.clear();
        // One character different.
        r.terminal.then(Script::Choice("deny"));
        let changed = run_cmd(&r, "c2", "npm tesT");
        assert_eq!(changed.response, "Denied on the machine.");
        assert!(matches!(r.terminal.sent()[0], Message::Propose { .. }));
        // Another sender id with the same text.
        r.terminal.clear();
        r.terminal.then(Script::Choice("deny"));
        use crate::connection::Executor;
        let other = r.actions.run(&command(
            "c3",
            "proposeCommand",
            "agent",
            "k2",
            propose_args(&r, "npm test"),
        ));
        assert_eq!(other.response, "Denied on the machine.");
        assert!(matches!(r.terminal.sent()[0], Message::Propose { .. }));
    }

    #[test]
    fn deny_answers_rejected_and_runs_nothing() {
        let r = rig();
        r.terminal.then(Script::Choice("deny"));
        let reply = run_cmd(&r, "c1", "npm test");
        assert_eq!(reply.outcome, Outcome::Refused);
        assert_eq!(reply.response, "Denied on the machine.");
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 1);
        assert!(matches!(sent[0], Message::Propose { .. }));
    }

    #[test]
    fn no_answer_withdraws_and_leaves_a_missed_entry() {
        let r = rig();
        r.terminal.then(Script::Silence);
        let reply = run_cmd(&r, "c1", "npm test");
        assert_eq!(reply.outcome, Outcome::Refused);
        assert_eq!(reply.response, "No answer on the machine.");
        let sent = r.terminal.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(matches!(sent[0], Message::Propose { .. }));
        assert_eq!(sent[1], Message::Withdraw { id: "c1".into() });
        let list = r.missed.list();
        assert_eq!(list.len(), 1);
        let e = &list[0].entry;
        assert_eq!(e.kind, missed::APPROVAL);
        assert_eq!(e.command_id, "c1");
        assert_eq!(e.action, "proposeCommand");
        assert_eq!(e.repo, "app");
        // No path and no command in the entry.
        let text = serde_json::to_string(e).unwrap();
        assert!(
            !text.contains("npm test") && !text.contains("Projects"),
            "{text}"
        );
    }

    #[test]
    fn a_late_decision_is_ignored() {
        let r = rig();
        r.terminal.then(Script::Late("once"));
        let reply = run_cmd(&r, "c1", "npm test");
        assert_eq!(reply.response, "No answer on the machine.");
        let sent = r.terminal.sent();
        assert!(sent
            .iter()
            .all(|m| !matches!(m, Message::RunApproved { .. })));
        assert_eq!(sent.last(), Some(&Message::Withdraw { id: "c1".into() }));
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
    }

    #[test]
    fn an_unoffered_choice_counts_as_deny() {
        let r = rig();
        // An admin command offers "once" only.
        r.terminal.then(Script::Choice("30d"));
        let reply = run_cmd(&r, "c1", "sudo reboot");
        assert_eq!(reply.response, "Denied on the machine.");
        let sent = r.terminal.sent();
        assert_eq!(propose_of(&sent[0]).2, &["once"]);
        assert_eq!(sent.len(), 1);
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
        // Nonsense counts as deny too.
        r.terminal.then(Script::Choice("always"));
        assert_eq!(
            run_cmd(&r, "c2", "npm test").response,
            "Denied on the machine."
        );
    }

    #[test]
    fn a_folder_outside_the_allowed_folders_is_refused_with_no_prompt() {
        let r = rig();
        use crate::connection::Executor;
        let reply = r.actions.run(&command(
            "c1",
            "proposeCommand",
            "agent",
            "k1",
            json!({ "path": r.outside.display().to_string(), "command": "dir" }),
        ));
        assert_eq!(reply.outcome, Outcome::Refused);
        assert_eq!(
            reply.response,
            "That folder is not an allowed folder on this machine."
        );
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
        // A bad path text is refused too, with a fixed reason.
        for bad in [r"\\host\share", "relative", r"C:\a\..\b"] {
            let reply = r.actions.run(&command(
                "c2",
                "proposeCommand",
                "agent",
                "k1",
                json!({ "path": bad, "command": "dir" }),
            ));
            assert_eq!(reply.outcome, Outcome::Refused, "{bad}");
            assert!(!reply.response.contains("host"), "{}", reply.response);
        }
        assert!(r.terminal.sent().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_bad_command_is_refused_before_the_terminal_is_touched() {
        let r = rig();
        let long = "a".repeat(2001);
        let ok_len = "a".repeat(2000);
        for bad in [
            "a\nb",
            "a\r",
            "tab\there",
            "nul\u{0}x",
            "line\u{2028}sep",
            "git status # \u{202E}x\u{202C}",
            "git\u{200B} status",
            "",
            "   ",
            long.as_str(),
        ] {
            let reply = run_cmd(&r, "c1", bad);
            assert_eq!(reply.outcome, Outcome::Refused, "{bad:?}");
        }
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
        // Exactly 2000 passes the check.
        r.terminal.then(Script::Choice("deny"));
        assert_eq!(
            run_cmd(&r, "c2", &ok_len).response,
            "Denied on the machine."
        );
    }

    /// The test above for a Mac: a command is typed into zsh or bash, so it
    /// is 1023 bytes at most and holds nothing that the shell would change.
    /// The sender reads the cause.
    #[cfg(unix)]
    #[test]
    fn a_command_that_a_mac_shell_would_change_is_refused_with_the_cause() {
        let r = rig();
        let long = "a".repeat(2001);
        let over = "a".repeat(1024);
        let wide = "\u{e9}".repeat(512);
        for (bad, why) in [
            ("a\nb", "one line"),
            ("a\r", "one line"),
            ("tab\there", "one line"),
            ("nul\u{0}x", "one line"),
            ("line\u{2028}sep", "one line"),
            ("git status # \u{202E}x\u{202C}", "text-direction"),
            ("git\u{200B} status", "invisible"),
            ("", "needs args.command"),
            ("   ", "needs args.command"),
            (long.as_str(), "over 2000 characters"),
            (over.as_str(), "over 1023 bytes"),
            (wide.as_str(), "over 1023 bytes"),
            ("echo !!", "from history"),
            ("echo 'wow!x'", "from history"),
            ("^ls^rm", "starts with a `^`"),
            ("echo 'caf\u{e9}'", "outside ASCII"),
            (
                "./dump 'x\u{a0}\u{a0}\u{a0}touch CANARY #'",
                "outside ASCII",
            ),
        ] {
            let reply = run_cmd(&r, "c1", bad);
            assert_eq!(reply.outcome, Outcome::Refused, "{bad:?}");
            assert!(reply.response.contains(why), "{}", reply.response);
        }
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
        // Exactly 1023 passes the check.
        r.terminal.then(Script::Choice("deny"));
        assert_eq!(
            run_cmd(&r, "c2", &"a".repeat(1023)).response,
            "Denied on the machine."
        );
    }

    #[test]
    fn the_args_must_be_exactly_path_and_command() {
        let r = rig();
        use crate::connection::Executor;
        let path = r.app.display().to_string();
        for args in [
            json!({ "path": path, "command": "dir", "cwd": "x" }),
            json!({ "path": path }),
            json!({ "command": "dir" }),
            json!({ "path": 1, "command": "dir" }),
            json!({ "path": path, "command": ["dir"] }),
            json!("dir"),
            Value::Null,
        ] {
            let reply = r
                .actions
                .run(&command("c1", "proposeCommand", "agent", "k1", args));
            assert_eq!(reply.outcome, Outcome::Refused);
        }
        assert!(r.terminal.sent().is_empty());
    }

    #[test]
    fn an_unknown_recipe_and_bad_params_are_refused() {
        let r = rig();
        save_recipe(
            &r,
            recipe(
                &r,
                "cargo build --profile {mode}",
                vec![choice_param("mode")],
            ),
        );
        let refused_args = [
            json!({ "name": "nope" }),
            json!({ "name": "Bad Name" }),
            json!({ "name": "build" }),
            json!({ "name": "build", "params": { "mode": "fast" } }),
            json!({ "name": "build", "params": { "mode": 1 } }),
            json!({ "name": "build", "params": { "mode": "debug", "extra": "x" } }),
            json!({ "name": "build", "params": ["debug"] }),
            json!({ "name": "build", "params": null }),
            json!({ "name": "build", "params": { "mode": "debug" }, "path": "C:\\x" }),
            json!({ "name": "build", "params": { "mode": "d".repeat(201) } }),
            json!({ "params": { "mode": "debug" } }),
            json!(["build"]),
        ];
        for args in refused_args {
            let reply = run_recipe_cmd(&r, "c1", args.clone());
            assert_eq!(reply.outcome, Outcome::Refused, "{args}");
        }
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
    }

    #[test]
    fn a_missing_or_damaged_recipes_file_refuses() {
        let r = rig();
        let reply = run_recipe_cmd(&r, "c1", json!({ "name": "build" }));
        assert_eq!(reply.outcome, Outcome::Refused);
        fs::write(r.home.join(recipes::RECIPES_FILE), "{ not json").unwrap();
        let reply = run_recipe_cmd(&r, "c2", json!({ "name": "build" }));
        assert_eq!(reply.outcome, Outcome::Refused);
        assert!(reply.response.contains("damaged"), "{}", reply.response);
    }

    #[test]
    fn a_recipe_runs_from_its_own_folder_and_a_timed_grant_follows_its_params() {
        let r = rig();
        save_recipe(
            &r,
            recipe(
                &r,
                "cargo build --profile {mode}",
                vec![choice_param("mode")],
            ),
        );
        r.terminal.then(Script::Choice("7d"));
        let reply = run_recipe_cmd(
            &r,
            "c1",
            json!({ "name": "build", "params": { "mode": "debug" } }),
        );
        assert_eq!(reply.response, APPROVED);
        let sent = r.terminal.sent();
        let (folder, command, choices, _, recipe_ref) = propose_of(&sent[0]);
        assert_eq!(*folder, resolved(&r.app));
        assert_eq!(command, "cargo build --profile debug");
        assert_eq!(choices, &["once", "1d", "7d", "30d"]);
        assert_eq!(
            recipe_ref,
            &Some(RecipeRef {
                name: "build".into(),
                title: "Build it".into()
            })
        );
        match &sent[1] {
            Message::RunApproved { label, .. } => assert_eq!(label, "Build it"),
            other => panic!("{other:?}"),
        }
        // The same params: no prompt.
        r.terminal.clear();
        let again = run_recipe_cmd(
            &r,
            "c2",
            json!({ "name": "build", "params": { "mode": "debug" } }),
        );
        assert!(again.response.starts_with("Ran under your approval"));
        // Other params: a prompt.
        r.terminal.clear();
        r.terminal.then(Script::Choice("deny"));
        let other = run_recipe_cmd(
            &r,
            "c3",
            json!({ "name": "build", "params": { "mode": "release" } }),
        );
        assert_eq!(other.response, "Denied on the machine.");
    }

    #[cfg(windows)]
    #[test]
    fn a_recipe_with_a_text_param_offers_once_only() {
        let r = rig();
        save_recipe(
            &r,
            recipe(&r, "git commit -m {msg}", vec![text_param("msg")]),
        );
        r.terminal.then(Script::Choice("1d"));
        let reply = run_recipe_cmd(
            &r,
            "c1",
            json!({ "name": "build", "params": { "msg": "it's fine" } }),
        );
        // 1d was not offered, so it counts as deny.
        assert_eq!(reply.response, "Denied on the machine.");
        let sent = r.terminal.sent();
        let (_, command, choices, _, _) = propose_of(&sent[0]);
        assert_eq!(choices, &["once"]);
        assert_eq!(command, "git commit -m 'it''s fine'");
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
    }

    /// The test above with the literal of zsh and bash.
    #[cfg(unix)]
    #[test]
    fn a_mac_recipe_with_a_text_param_offers_once_only() {
        let r = rig();
        save_recipe(
            &r,
            recipe(&r, "git commit -m {msg}", vec![text_param("msg")]),
        );
        r.terminal.then(Script::Choice("1d"));
        let reply = run_recipe_cmd(
            &r,
            "c1",
            json!({ "name": "build", "params": { "msg": "it's fine" } }),
        );
        // 1d was not offered, so it counts as deny.
        assert_eq!(reply.response, "Denied on the machine.");
        let sent = r.terminal.sent();
        let (_, command, choices, _, _) = propose_of(&sent[0]);
        assert_eq!(choices, &["once"]);
        assert_eq!(command, r"git commit -m 'it'\''s fine'");
        assert!(timed::load(&r.home, timed::now_ms()).entries.is_empty());
    }

    /// A value that the Terminal would answer with a bare deny is refused
    /// here, with the cause.
    #[cfg(unix)]
    #[test]
    fn a_recipe_value_that_a_mac_shell_would_change_is_refused_with_the_cause() {
        let r = rig();
        save_recipe(&r, recipe(&r, "echo {msg}", vec![text_param("msg")]));
        for (id, value, why) in [
            (
                "c1",
                "wow!x",
                "`!` that zsh or bash would replace from history",
            ),
            (
                "c2",
                "it\u{2019}s",
                "a character outside ASCII, which a key binding of the shell could change",
            ),
        ] {
            let reply = run_recipe_cmd(
                &r,
                id,
                json!({ "name": "build", "params": { "msg": value } }),
            );
            assert_eq!(reply.outcome, Outcome::Refused);
            assert!(reply.response.contains(why), "{}", reply.response);
        }
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
    }

    /// The test above with the path forms of a Mac.
    #[cfg(unix)]
    #[test]
    fn a_bad_unix_path_is_refused_with_no_prompt() {
        use crate::connection::Executor;
        let r = rig();
        // The second one is an allowed folder under another spelling.
        let dotted = format!("{}/../app", r.app.display());
        for bad in ["//host/share", &dotted, "~/app", "/"] {
            let reply = r.actions.run(&command(
                "c1",
                "proposeCommand",
                "agent",
                "k1",
                json!({ "path": bad, "command": "ls" }),
            ));
            assert_eq!(reply.outcome, Outcome::Refused, "{bad}");
            assert!(!reply.response.contains("host"), "{}", reply.response);
        }
        assert!(r.terminal.sent().is_empty());
        assert_eq!(*r.terminal.ensures.lock().unwrap(), 0);
    }

    #[test]
    fn a_recipe_folder_that_left_the_allowed_folders_is_refused() {
        let r = rig();
        save_recipe(&r, recipe(&r, "dir", vec![]));
        // The owner narrows the allowed folders afterwards.
        {
            let mut loaded = r.policy.write().unwrap();
            let mut p = loaded.policy().clone();
            p.allowed_folders = vec![r.outside.clone()];
            *loaded = Loaded::Read(p);
        }
        let reply = run_recipe_cmd(&r, "c1", json!({ "name": "build" }));
        assert_eq!(reply.outcome, Outcome::Refused);
        assert!(r.terminal.sent().is_empty());
    }

    #[test]
    fn a_switch_turned_off_refuses_and_reads_no_args() {
        let r = rig_with(true, |p| {
            p.senders.agent_keys.propose_command = false;
            p.senders.agent_keys.run_recipe = false;
        });
        use crate::connection::Executor;
        for name in ["proposeCommand", "runRecipe"] {
            let reply = r
                .actions
                .run(&command("c1", name, "agent", "k1", json!({ "junk": 1 })));
            assert_eq!(reply.outcome, Outcome::Refused);
            assert_eq!(
                reply.response,
                format!("Refused: {}.", Refusal::ActionOff.reason())
            );
        }
        assert!(r.terminal.sent().is_empty());
        // The other sender kind still has them on.
        r.terminal.then(Script::Choice("once"));
        let reply = r.actions.run(&command(
            "c2",
            "proposeCommand",
            "oauth",
            "k1",
            propose_args(&r, "dir"),
        ));
        assert_eq!(reply.response, APPROVED);
        // An unknown sender kind is refused first.
        let reply = r.actions.run(&command(
            "c3",
            "proposeCommand",
            "stranger",
            "k1",
            propose_args(&r, "dir"),
        ));
        assert_eq!(
            reply.response,
            format!("Refused: {}.", Refusal::UnknownSender.reason())
        );
    }

    #[test]
    fn a_terminal_that_cannot_start_fails_the_command() {
        let r = rig_with(false, |_| {});
        let reply = run_cmd(&r, "c1", "npm test");
        assert_eq!(reply.outcome, Outcome::Failed);
        assert_eq!(reply.response, "The 626 Labs Terminal did not start.");
        assert!(r.terminal.sent().is_empty());
        assert!(r.missed.list().is_empty());
    }

    #[test]
    fn a_timed_run_also_needs_a_terminal() {
        let r = rig();
        r.terminal.then(Script::Choice("1d"));
        run_cmd(&r, "c1", "npm test");
        r.terminal.clear();
        // The grant is live, but the Terminal is gone and cannot start.
        r.terminal.starts.store(false, Ordering::SeqCst);
        let reply = run_cmd(&r, "c2", "npm test");
        assert_eq!(reply.outcome, Outcome::Failed);
        assert_eq!(reply.response, "The 626 Labs Terminal did not start.");
        assert!(r.terminal.sent().is_empty());
    }

    #[test]
    fn no_sender_id_means_no_timed_approval() {
        let r = rig();
        use crate::connection::Executor;
        r.terminal.then(Script::Choice("30d"));
        let reply = r.actions.run(&command(
            "c1",
            "proposeCommand",
            "agent",
            "",
            propose_args(&r, "npm test"),
        ));
        // 30d was not offered without a key: deny.
        assert_eq!(reply.response, "Denied on the machine.");
        assert_eq!(propose_of(&r.terminal.sent()[0]).2, &["once"]);
    }

    #[test]
    fn a_second_proposal_while_one_waits_is_refused() {
        let r = rig();
        let pr = r.actions.proposals.as_ref().unwrap();
        let _held = pr.turn.lock().unwrap();
        let reply = run_cmd(&r, "c1", "npm test");
        assert_eq!(reply.outcome, Outcome::Refused);
        assert!(reply.response.contains("already waiting"));
        assert!(r.terminal.sent().is_empty());
    }

    #[test]
    fn prompts_are_capped_per_sender_kind() {
        let r = rig();
        let pr = Proposals::new(r.home.clone(), r.terminal.clone(), None)
            .with_machine_id(|| "m_1".to_owned())
            .with_wait(Duration::from_millis(50));
        let actions = Actions::new(Arc::clone(&r.policy), r.desktop.clone()).with_proposals(pr);
        use crate::connection::Executor;
        for i in 0..approval::RATE_LIMIT {
            r.terminal.then(Script::Choice("deny"));
            let reply = actions.run(&command(
                &format!("c{i}"),
                "proposeCommand",
                "agent",
                "k1",
                propose_args(&r, "dir"),
            ));
            assert_eq!(reply.response, "Denied on the machine.");
        }
        let reply = actions.run(&command(
            "cx",
            "proposeCommand",
            "agent",
            "k1",
            propose_args(&r, "dir"),
        ));
        assert!(reply.response.contains("too many"), "{}", reply.response);
    }

    #[test]
    fn nothing_but_ids_reaches_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(ActivityLog::new(dir.path(), 1 << 20, 1));
        let r = rig();
        let pr = Proposals::new(r.home.clone(), r.terminal.clone(), Some(Arc::clone(&log)))
            .with_machine_id(|| "m_1".to_owned())
            .with_wait(Duration::from_millis(100));
        let actions = Actions::new(Arc::clone(&r.policy), r.desktop.clone()).with_proposals(pr);
        use crate::connection::Executor;
        r.terminal.then(Script::Choice("7d"));
        actions.run(&command(
            "c1",
            "proposeCommand",
            "agent",
            "k1",
            propose_args(&r, "secret-command --token"),
        ));
        r.terminal.then(Script::Silence);
        actions.run(&command(
            "c2",
            "proposeCommand",
            "agent",
            "k1",
            propose_args(&r, "another-secret"),
        ));
        let text = fs::read_to_string(dir.path().join("agent.log")).unwrap();
        assert!(text.contains("approval proposeCommand c1 7d"), "{text}");
        assert!(text.contains("timed granted"), "{text}");
        assert!(
            text.contains("approval proposeCommand c2 noAnswer"),
            "{text}"
        );
        for leak in ["secret", "token", "Projects", "Duet"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }
}
