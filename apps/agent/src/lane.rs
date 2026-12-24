//! The lane: may this machine reach the Lab at all.
//!
//! Ground rule 1 says that an employer machine is never enrolled. One build
//! serves both kinds of machine: `lane.json` in the Agent home says `lab` or
//! `local`. The lane is read once at start-up and never changes while the
//! process lives. Only [`Lane::Lab`] may call the Lab.
//!
//! Two layers hold that. At start-up [`wire`] makes the real key store and
//! the real Lab transports for the Lab lane only. Every other lane gets
//! [`LocalOnly`], which has no network code and no Keychain code. And each
//! function that would call the Lab asks [`Lane::may_call_lab`] first. The
//! tests at the end read the source for both.
//!
//! Every doubt is `local`: a file that is damaged, too long, a link or not
//! readable is read as `local` and is not rewritten. Nothing that arrives
//! from outside can write the file. The one writer is [`Chooser`], for the
//! first-run question of a machine that has no lane yet. There is no way back
//! from `local` in the app: a person removes the file by hand.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity_log::ActivityLog;
use crate::enroll_flow::EnrollFlow;
use crate::enrollment::{self, LabTransport};
use crate::identity::{KeyStore, MachineKey, MachineStore};
use crate::keystore::SecretStore;
use crate::machine_call::MachineTransport;
use crate::pairing::PairFlow;
use crate::phone_answer::PhoneAnswers;
use crate::phones::{Phones, SealStore};

pub const LANE_FILE: &str = "lane.json";
/// A longer file is damaged.
const MAX_BYTES: u64 = 4096;
const VERSION: u32 = 1;
/// The fixed answer of everything that is off in a local lane.
pub const LOCAL_ONLY: &str = "This machine is local only.";
/// What the tray tooltip says in a local lane.
pub const TRAY_LOCAL: &str = "Local only";

/// The only two texts the app writes.
const LAB_TEXT: &str = r#"{"version":1,"lane":"lab"}"#;
const LOCAL_TEXT: &str = r#"{"version":1,"lane":"local"}"#;

const ALREADY_SET: &str = "The lane of this machine is already set.";
const ALREADY_THERE: &str = "The lane file is already there. Quit the Agent and start it again.";
const NOT_WRITTEN: &str = "The choice could not be saved.";

/// What `lane.json` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// There is no file.
    Missing,
    Lab,
    Local,
    /// There is something, and it cannot be trusted.
    Damaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// The lane of this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Lab,
    Local,
    /// The person has not chosen yet. It behaves as local in every way.
    Undecided,
}

impl Lane {
    pub fn may_call_lab(self) -> bool {
        matches!(self, Self::Lab)
    }
}

/// The lane for what is on the disk. A file says it. With no file, a machine
/// with an enrollment record is a Lab machine, and so is a Windows machine on
/// its first run, as before there were lanes. Any other machine must be asked.
pub fn decide(lane_file: FileState, machine_record_present: bool, platform: Platform) -> Lane {
    match lane_file {
        FileState::Local | FileState::Damaged => Lane::Local,
        FileState::Lab => Lane::Lab,
        FileState::Missing if machine_record_present => Lane::Lab,
        FileState::Missing => match platform {
            Platform::Windows => Lane::Lab,
            Platform::MacOs | Platform::Other => Lane::Undecided,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LaneFile {
    version: u32,
    lane: String,
}

/// The lane a file's bytes name, or `None` for anything but the two shapes.
fn parse(path: &Path) -> Option<FileState> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    // serde would also take an array as the two fields in order.
    if !text.trim_start().starts_with('{') {
        return None;
    }
    let file: LaneFile = serde_json::from_str(text).ok()?;
    match (file.version, file.lane.as_str()) {
        (VERSION, "lab") => Some(FileState::Lab),
        (VERSION, "local") => Some(FileState::Local),
        _ => None,
    }
}

/// Reads `lane.json`. Only "not there" is missing. A link, a folder and any
/// error are damaged. Nothing is written.
pub fn read(home: &Path) -> FileState {
    let path = home.join(LANE_FILE);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => FileState::Missing,
        Ok(m) if m.is_file() && m.len() <= MAX_BYTES => parse(&path).unwrap_or(FileState::Damaged),
        _ => FileState::Damaged,
    }
}

/// The lane for this process. Called once, at start-up. A `machine.json` that
/// does not load is no record.
pub fn at_start(home: &Path) -> Lane {
    decide(
        read(home),
        enrollment::load_machine(home).is_some(),
        Platform::current(),
    )
}

/// What stands where the key store and the Lab would be, in a local lane.
/// Every call is refused. It opens nothing.
pub struct LocalOnly;

fn refused<T>() -> Result<T, String> {
    Err(LOCAL_ONLY.to_owned())
}

impl SecretStore for LocalOnly {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        refused()
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        refused()
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        refused()
    }
}

impl LabTransport for LocalOnly {
    fn post_json(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
        refused()
    }
}

impl MachineTransport for LocalOnly {
    fn call(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
        refused()
    }
}

/// Makes the signed transport of an enrolled machine from its id and key.
pub type Dial = Arc<dyn Fn(String, MachineKey) -> Arc<dyn MachineTransport> + Send + Sync>;

/// The pieces that hold a key or reach the Lab.
pub struct Parts {
    pub secrets: Arc<dyn SecretStore>,
    pub lab: Arc<dyn LabTransport>,
    pub dial: Dial,
}

/// The pieces for a lane. `real` runs for the Lab lane only.
pub fn wire(lane: Lane, real: impl FnOnce() -> Parts) -> Parts {
    if lane.may_call_lab() {
        return real();
    }
    Parts {
        secrets: Arc::new(LocalOnly),
        lab: Arc::new(LocalOnly),
        dial: Arc::new(|_, _| Arc::new(LocalOnly)),
    }
}

/// The way to a signed line to the Lab.
#[derive(Clone)]
pub struct Line {
    lane: Lane,
    home: PathBuf,
    keys: Arc<dyn KeyStore>,
    dial: Dial,
}

impl Line {
    /// A line, when the lane allows it and both the machine id and the key
    /// are here. The key is read only for a machine that has a record.
    pub fn open(&self) -> Option<Arc<dyn MachineTransport>> {
        if !self.lane.may_call_lab() {
            return None;
        }
        let machine = enrollment::load_machine(&self.home)?;
        let key = self.keys.load().ok()??;
        Some((self.dial)(machine.machine_id, key))
    }
}

/// Everything the app builds that could use a key or the Lab.
pub struct Flows {
    pub line: Line,
    pub phones: Arc<Phones>,
    pub pair: Arc<PairFlow>,
    pub answers: Arc<PhoneAnswers>,
    pub enroll: Arc<EnrollFlow>,
}

/// Builds the flows of the app from the lane's pieces.
pub fn flows(lane: Lane, home: &Path, parts: Parts, log: Option<Arc<ActivityLog>>) -> Flows {
    let keys: Arc<dyn KeyStore> = Arc::new(MachineStore::new(Arc::clone(&parts.secrets)));
    let line = Line {
        lane,
        home: home.to_owned(),
        keys: Arc::clone(&keys),
        dial: parts.dial,
    };
    let id_home = home.to_owned();
    let phones = Phones::new(
        home.to_owned(),
        Arc::new(SealStore::new(parts.secrets)),
        Box::new(move || {
            enrollment::load_machine(&id_home)
                .map(|m| m.machine_id)
                .unwrap_or_default()
        }),
        log.clone(),
    );
    let pair_line = line.clone();
    let pair = PairFlow::new(
        lane,
        Arc::clone(&phones),
        Box::new(move || pair_line.open()),
    );
    let (answer_line, name_home) = (line.clone(), home.to_owned());
    let answers = PhoneAnswers::new(
        lane,
        Arc::clone(&phones),
        Box::new(move || answer_line.open()),
        Box::new(move || {
            enrollment::load_machine(&name_home)
                .map(|m| m.name)
                .unwrap_or_default()
        }),
        log,
    );
    let enroll = EnrollFlow::new(lane, home.to_owned(), keys, parts.lab);
    Flows {
        line,
        phones,
        pair,
        answers,
        enroll,
    }
}

/// A click in the first-run question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Lab,
    Local,
}

/// What the Status view shows about the lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum LaneView {
    /// Nothing to say.
    Lab,
    Local,
    /// The first-run question.
    Ask,
    /// The Lab was chosen. It starts with the next start of the Agent.
    Restart,
}

/// The first-run question, and the one writer of `lane.json`.
pub struct Chooser {
    lane: Lane,
    home: PathBuf,
    chosen: Mutex<Option<Choice>>,
}

impl Chooser {
    pub fn new(lane: Lane, home: PathBuf) -> Self {
        Self {
            lane,
            home,
            chosen: Mutex::new(None),
        }
    }

    pub fn view(&self) -> LaneView {
        match (self.lane, *self.chosen.lock().unwrap()) {
            (Lane::Lab, _) => LaneView::Lab,
            (Lane::Local, _) | (Lane::Undecided, Some(Choice::Local)) => LaneView::Local,
            (Lane::Undecided, Some(Choice::Lab)) => LaneView::Restart,
            (Lane::Undecided, None) => LaneView::Ask,
        }
    }

    /// Saves the person's choice. Only for a process with no lane, only once,
    /// and never over a file that is there. The process keeps its lane: a
    /// choice of the Lab takes a new start.
    pub fn record_choice(&self, choice: Choice) -> Result<LaneView, &'static str> {
        {
            let mut chosen = self.chosen.lock().unwrap();
            if self.lane != Lane::Undecided || chosen.is_some() {
                return Err(ALREADY_SET);
            }
            let text = match choice {
                Choice::Lab => LAB_TEXT,
                Choice::Local => LOCAL_TEXT,
            };
            crate::files::make_dir(&self.home).map_err(|_| NOT_WRITTEN)?;
            crate::files::write_new(&self.home.join(LANE_FILE), text).map_err(|e| {
                match e.kind() {
                    io::ErrorKind::AlreadyExists => ALREADY_THERE,
                    _ => NOT_WRITTEN,
                }
            })?;
            *chosen = Some(choice);
        }
        Ok(self.view())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::{Connection, ConnectionView, Finished, RefuseAll, Timing};
    use crate::enroll_flow::EnrollView;
    use crate::enrollment::{HttpsLab, MachineRecord};
    use crate::keystore::MemorySecrets;
    use crate::machine_call::HttpsMachine;
    use crate::pairing::PairView;
    use crate::phone_answer::Request;
    use crate::phone_crypto::vectors;
    use crate::phones::{MemorySealKeys, Phone};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const PLATFORMS: [Platform; 3] = [Platform::Windows, Platform::MacOs, Platform::Other];
    const SHUT: [Lane; 2] = [Lane::Local, Lane::Undecided];

    #[test]
    fn decide_answers_the_whole_table() {
        use FileState::{Damaged, Local as SaysLocal, Missing};
        use Lane::{Lab, Local, Undecided};
        use Platform::{MacOs, Other, Windows};
        let table = [
            (Missing, false, Windows, Lab),
            (Missing, false, MacOs, Undecided),
            (Missing, false, Other, Undecided),
            (Missing, true, Windows, Lab),
            (Missing, true, MacOs, Lab),
            (Missing, true, Other, Lab),
            (FileState::Lab, false, Windows, Lab),
            (FileState::Lab, false, MacOs, Lab),
            (FileState::Lab, false, Other, Lab),
            (FileState::Lab, true, Windows, Lab),
            (FileState::Lab, true, MacOs, Lab),
            (FileState::Lab, true, Other, Lab),
            (SaysLocal, false, Windows, Local),
            (SaysLocal, false, MacOs, Local),
            (SaysLocal, false, Other, Local),
            (SaysLocal, true, Windows, Local),
            (SaysLocal, true, MacOs, Local),
            (SaysLocal, true, Other, Local),
            (Damaged, false, Windows, Local),
            (Damaged, false, MacOs, Local),
            (Damaged, false, Other, Local),
            (Damaged, true, Windows, Local),
            (Damaged, true, MacOs, Local),
            (Damaged, true, Other, Local),
        ];
        for (file, record, platform, want) in table {
            assert_eq!(
                decide(file, record, platform),
                want,
                "{file:?} {record} {platform:?}"
            );
        }
        assert!(Lab.may_call_lab());
        assert!(!Local.may_call_lab() && !Undecided.may_call_lab());
    }

    fn home_with(bytes: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LANE_FILE), bytes).unwrap();
        dir
    }

    fn file_bytes(home: &Path) -> Vec<u8> {
        fs::read(home.join(LANE_FILE)).unwrap()
    }

    fn assert_damaged(home: &Path, what: &str) {
        assert_eq!(read(home), FileState::Damaged, "{what}");
        for platform in PLATFORMS {
            for record in [false, true] {
                assert_eq!(decide(read(home), record, platform), Lane::Local, "{what}");
            }
        }
    }

    #[test]
    fn only_the_two_shapes_are_read() {
        for (text, want) in [
            (LAB_TEXT, FileState::Lab),
            (LOCAL_TEXT, FileState::Local),
            (
                "{\r\n  \"lane\": \"local\",\r\n  \"version\": 1\r\n}\r\n",
                FileState::Local,
            ),
        ] {
            assert_eq!(read(home_with(text.as_bytes()).path()), want, "{text}");
        }
        let none = tempfile::tempdir().unwrap();
        assert_eq!(read(none.path()), FileState::Missing);
        assert_eq!(read(&none.path().join("no home")), FileState::Missing);
    }

    #[test]
    fn each_damaged_shape_is_local() {
        let long = format!("{LAB_TEXT}{}", " ".repeat(5 * 1024));
        let shapes: [(&str, &[u8]); 16] = [
            ("bad JSON", b"{\"version\":1,"),
            ("version 2", b"{\"version\":2,\"lane\":\"lab\"}"),
            ("version as text", b"{\"version\":\"1\",\"lane\":\"lab\"}"),
            ("lane LAB", b"{\"version\":1,\"lane\":\"LAB\"}"),
            ("lane work", b"{\"version\":1,\"lane\":\"work\"}"),
            ("lane object", b"{\"version\":1,\"lane\":{\"lab\":null}}"),
            ("an array", b"[1,\"lab\"]"),
            ("a word", b"lab"),
            (
                "an extra field",
                b"{\"version\":1,\"lane\":\"lab\",\"x\":1}",
            ),
            (
                "a field twice",
                b"{\"version\":1,\"lane\":\"local\",\"lane\":\"lab\"}",
            ),
            ("no version", b"{\"lane\":\"lab\"}"),
            ("text after it", b"{\"version\":1,\"lane\":\"lab\"}{}"),
            (
                "a byte order mark",
                b"\xef\xbb\xbf{\"version\":1,\"lane\":\"lab\"}",
            ),
            ("an empty file", b""),
            ("5 KB", long.as_bytes()),
            ("not UTF-8", b"{\"version\":1,\"lane\":\"lab\xff\"}"),
        ];
        for (what, bytes) in shapes {
            let dir = home_with(bytes);
            assert_damaged(dir.path(), what);
            assert_eq!(at_start(dir.path()), Lane::Local, "{what}");
            assert_eq!(file_bytes(dir.path()), bytes, "{what}");
        }
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(LANE_FILE)).unwrap();
        assert_damaged(dir.path(), "a folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_a_file_that_cannot_be_read_is_local() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let good = home_with(LAB_TEXT.as_bytes());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LANE_FILE);
        symlink(good.path().join(LANE_FILE), &path).unwrap();
        assert_damaged(dir.path(), "a link to a good file");

        fs::remove_file(&path).unwrap();
        symlink(dir.path().join("nothing"), &path).unwrap();
        assert_damaged(dir.path(), "a link to nothing");

        let shut = home_with(LAB_TEXT.as_bytes());
        let file = shut.path().join(LANE_FILE);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        assert_damaged(shut.path(), "no right to read it");
    }

    /// A key store and a Lab that count the call and then fail the test. The
    /// count is for a call on a thread of its own.
    #[derive(Default)]
    struct Forbidden(AtomicUsize);

    impl Forbidden {
        fn hit(&self) -> ! {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("a local lane reached the key store or the Lab");
        }

        fn hits(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }

        fn parts(self: &Arc<Self>) -> Parts {
            let dialled = Arc::clone(self);
            Parts {
                secrets: self.clone(),
                lab: self.clone(),
                dial: Arc::new(move |_, _| -> Arc<dyn MachineTransport> { dialled.hit() }),
            }
        }
    }

    impl SecretStore for Forbidden {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            self.hit()
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            self.hit()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            self.hit()
        }
    }

    impl LabTransport for Forbidden {
        fn post_json(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
            self.hit()
        }
    }

    impl MachineTransport for Forbidden {
        fn call(&self, _: &str, _: &Value) -> Result<(u16, Value), String> {
            self.hit()
        }
    }

    fn record() -> MachineRecord {
        MachineRecord {
            machine_id: "machine_1".into(),
            name: "mac".into(),
            enrolled_at_ms: 1,
        }
    }

    /// An Agent home with all that would make a Lab machine use its key: a
    /// record and a paired phone.
    fn enrolled_home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        enrollment::save_machine(dir.path(), &record()).unwrap();
        let phones = Phones::new(
            dir.path().to_owned(),
            Arc::new(MemorySealKeys::default()),
            Box::new(|| "machine_1".to_owned()),
            None,
        );
        let pairing = vectors::pairing(0);
        let phone = Phone {
            id: "p1".into(),
            name: "Fold".into(),
            approval_key: vectors::text(&pairing, "approvalKey").into(),
            lab_key: vectors::text(&pairing, "labKey").into(),
            paired_at_ms: 1,
            suspended: false,
        };
        phones.add("machine_1", phone, &[0; 32]).unwrap();
        dir
    }

    fn request() -> Request {
        Request {
            command_id: "c1".into(),
            sender_kind: "agent".into(),
            sender_name: "Duet".into(),
            folder: "/Users/someone/app".into(),
            command: "git status".into(),
            recipe_hash: String::new(),
            recipe_title: String::new(),
            sends_output: false,
            admin: false,
            expires_at_ms: 1,
        }
    }

    /// Every flow that needs no window, in a local lane.
    fn run_every_flow(lane: Lane, home: &Path, flows: &Flows) {
        let local = EnrollView::LocalOnly {
            reason: LOCAL_ONLY.into(),
        };
        // Start-up, enroll start (and with it the poll) and reset.
        assert_eq!(flows.enroll.view(), local);
        assert_eq!(flows.enroll.start(), local);
        assert_eq!(flows.enroll.reset(), local);
        assert_eq!(flows.enroll.view(), local);
        // The signed machine call.
        assert!(flows.line.open().is_none());
        // Pairing.
        assert_eq!(
            flows.pair.start(),
            PairView::Failed {
                reason: LOCAL_ONLY.into()
            }
        );
        assert_eq!(flows.pair.cancel(), PairView::Idle);
        assert_eq!(flows.pair.confirm(1), PairView::Idle);
        assert_eq!(flows.pair.view(), PairView::Idle);
        // A phone answer.
        let deadline = Instant::now() + Duration::from_secs(5);
        assert!(flows
            .answers
            .offer(request(), deadline, Box::new(|_| panic!("no answer")))
            .is_none());
        // The connection loop and the heartbeat.
        let line = Arc::new(Forbidden::default());
        let connection = Connection::new(
            lane,
            line.clone(),
            Arc::new(RefuseAll),
            None,
            Finished::in_memory(),
            Timing::default(),
            None,
            None,
        );
        connection.set_on_heartbeat(Box::new(|_| panic!("no heartbeat")));
        connection.start();
        Arc::clone(&connection).run();
        assert_eq!(connection.view(), ConnectionView::Stopped);
        assert_eq!(line.hits(), 0);
        // The Phones view's list reads no key.
        let _ = flows.phones.view();
        // The record stays: nothing reset it.
        assert!(enrollment::load_machine(home).is_some());
    }

    #[test]
    fn a_local_lane_builds_none_of_the_real_pieces() {
        for lane in SHUT {
            let dir = enrolled_home();
            let built = AtomicUsize::new(0);
            let spy = Arc::new(Forbidden::default());
            let parts = wire(lane, || {
                built.fetch_add(1, Ordering::SeqCst);
                spy.parts()
            });
            assert_eq!(built.load(Ordering::SeqCst), 0, "{lane:?}");
            assert_eq!(parts.secrets.get("machine-key"), refused());
            assert_eq!(parts.lab.post_json("/x", &json!({})), refused());
            let key = MachineKey::from_seed([1; 32]);
            let stand_in = (parts.dial)("machine_1".into(), key);
            assert_eq!(stand_in.call("poll_ide_commands", &json!({})), refused());
            run_every_flow(lane, dir.path(), &flows(lane, dir.path(), parts, None));
            assert_eq!(spy.hits(), 0);
        }
        let built = AtomicUsize::new(0);
        let _ = wire(Lane::Lab, || {
            built.fetch_add(1, Ordering::SeqCst);
            Arc::new(Forbidden::default()).parts()
        });
        assert_eq!(built.load(Ordering::SeqCst), 1);
    }

    /// The second layer: the real pieces are handed over all the same, and
    /// each flow stops at its own gate.
    #[test]
    fn each_flow_asks_the_gate_before_it_touches_a_piece() {
        for lane in SHUT {
            let dir = enrolled_home();
            let spy = Arc::new(Forbidden::default());
            let built = flows(lane, dir.path(), spy.parts(), None);
            run_every_flow(lane, dir.path(), &built);
            // A thread that should not be there would have had time to call.
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(spy.hits(), 0, "{lane:?}");
        }
    }

    /// The address is no address, so a gate that is gone fails with another
    /// reason and still sends nothing.
    #[test]
    fn the_real_transports_refuse_in_a_local_lane() {
        for lane in SHUT {
            let lab = HttpsLab::new(lane, "no address");
            assert_eq!(lab.post_json("/x", &json!({})), refused());
            let key = MachineKey::from_seed([1; 32]);
            let line = HttpsMachine::new(lane, "no address", "machine_1".into(), key);
            assert_eq!(line.call("poll_ide_commands", &json!({})), refused());
        }
    }

    #[test]
    fn a_local_or_damaged_file_is_never_rewritten() {
        for bytes in [LOCAL_TEXT.as_bytes(), b"{ \"lane\": ".as_slice()] {
            let dir = enrolled_home();
            fs::write(dir.path().join(LANE_FILE), bytes).unwrap();
            let lane = at_start(dir.path());
            assert_eq!(lane, Lane::Local);
            let spy = Arc::new(Forbidden::default());
            let parts = wire(lane, || spy.parts());
            run_every_flow(lane, dir.path(), &flows(lane, dir.path(), parts, None));
            let chooser = Chooser::new(lane, dir.path().to_owned());
            assert_eq!(chooser.view(), LaneView::Local);
            for choice in [Choice::Lab, Choice::Local] {
                assert_eq!(chooser.record_choice(choice), Err(ALREADY_SET));
            }
            assert_eq!(file_bytes(dir.path()), bytes);
            assert_eq!(spy.hits(), 0);
        }
    }

    #[test]
    fn the_choice_is_saved_once_and_only_while_undecided() {
        for (choice, text, after) in [
            (Choice::Local, LOCAL_TEXT, LaneView::Local),
            (Choice::Lab, LAB_TEXT, LaneView::Restart),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("agent");
            let chooser = Chooser::new(Lane::Undecided, home.clone());
            assert_eq!(chooser.view(), LaneView::Ask);
            assert_eq!(chooser.record_choice(choice), Ok(after));
            assert_eq!(chooser.view(), after);
            assert_eq!(file_bytes(&home), text.as_bytes());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(home.join(LANE_FILE))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o7777, 0o600);
            }
            // No second choice in the same process, so no way out of local.
            for again in [Choice::Lab, Choice::Local] {
                assert_eq!(chooser.record_choice(again), Err(ALREADY_SET));
            }
            assert_eq!(file_bytes(&home), text.as_bytes());
        }
        assert_eq!(LOCAL_TEXT, r#"{"version":1,"lane":"local"}"#);
        assert_eq!(LAB_TEXT, r#"{"version":1,"lane":"lab"}"#);

        for lane in [Lane::Lab, Lane::Local] {
            let dir = tempfile::tempdir().unwrap();
            let chooser = Chooser::new(lane, dir.path().to_owned());
            for choice in [Choice::Lab, Choice::Local] {
                assert_eq!(chooser.record_choice(choice), Err(ALREADY_SET));
            }
            assert_eq!(read(dir.path()), FileState::Missing, "{lane:?}");
        }
    }

    /// A person can write the file by hand while the question is up.
    #[test]
    fn a_choice_never_writes_over_a_file() {
        let dir = home_with(LOCAL_TEXT.as_bytes());
        let chooser = Chooser::new(Lane::Undecided, dir.path().to_owned());
        assert_eq!(chooser.record_choice(Choice::Lab), Err(ALREADY_THERE));
        assert_eq!(file_bytes(dir.path()), LOCAL_TEXT.as_bytes());
        assert_eq!(chooser.view(), LaneView::Ask);
    }

    #[test]
    fn the_window_sends_and_sees_fixed_words() {
        for (view, word) in [
            (LaneView::Lab, "lab"),
            (LaneView::Local, "local"),
            (LaneView::Ask, "ask"),
            (LaneView::Restart, "restart"),
        ] {
            assert_eq!(
                serde_json::to_value(view).unwrap(),
                json!({ "state": word })
            );
        }
        let choice = |text: &str| serde_json::from_value::<Choice>(json!(text)).ok();
        assert_eq!(choice("lab"), Some(Choice::Lab));
        assert_eq!(choice("local"), Some(Choice::Local));
        assert_eq!(choice("Lab"), None);
    }

    /// Windows with no file and no record: the views of before there were
    /// lanes, the key store unread and no file written.
    #[test]
    fn the_windows_first_run_is_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let lane = decide(read(dir.path()), false, Platform::Windows);
        assert_eq!(lane, Lane::Lab);
        let secrets = Arc::new(MemorySecrets::default());
        let parts = wire(lane, || Parts {
            secrets: secrets.clone(),
            ..Arc::new(Forbidden::default()).parts()
        });
        let built = flows(lane, dir.path(), parts, None);
        assert_eq!(built.enroll.view(), EnrollView::NotEnrolled);
        assert!(built.line.open().is_none());
        assert_eq!(built.pair.view(), PairView::Idle);
        assert_eq!(
            Chooser::new(lane, dir.path().to_owned()).view(),
            LaneView::Lab
        );
        assert_eq!(secrets.reads.load(Ordering::SeqCst), 0);
        assert_eq!(read(dir.path()), FileState::Missing);
    }

    #[test]
    fn an_enrolled_machine_with_no_file_is_as_before() {
        let dir = enrolled_home();
        assert_eq!(at_start(dir.path()), Lane::Lab);
        let secrets = Arc::new(MemorySecrets::default());
        MachineStore::new(secrets.clone())
            .save(&MachineKey::from_seed([9; 32]))
            .unwrap();
        let dialled = Arc::new(Mutex::new(Vec::new()));
        let seen = dialled.clone();
        let parts = wire(Lane::Lab, || Parts {
            secrets,
            lab: Arc::new(LocalOnly),
            dial: Arc::new(move |id, _| {
                seen.lock().unwrap().push(id);
                Arc::new(LocalOnly)
            }),
        });
        let built = flows(Lane::Lab, dir.path(), parts, None);
        assert!(matches!(built.enroll.view(), EnrollView::Enrolled { .. }));
        assert!(built.line.open().is_some());
        assert_eq!(*dialled.lock().unwrap(), ["machine_1"]);
        assert_eq!(read(dir.path()), FileState::Missing);
    }

    #[test]
    fn a_record_that_does_not_load_is_no_record() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(enrollment::MACHINE_FILE), "nope").unwrap();
        let want = decide(FileState::Missing, false, Platform::current());
        assert_eq!(at_start(dir.path()), want);
    }
}

/// These read the source, so they run on every platform.
#[cfg(test)]
mod pin_tests {
    use std::fs;
    use std::path::Path;

    /// Every function that sends to the Lab, or starts what does, and asks
    /// the gate itself.
    const GATED: [(&str, &str); 17] = [
        ("connection.rs", "call"),
        ("connection.rs", "complete"),
        ("connection.rs", "run"),
        ("connection.rs", "start"),
        ("enroll_flow.rs", "run"),
        ("enroll_flow.rs", "start"),
        ("enrollment.rs", "post_json"),
        ("lane.rs", "open"),
        ("lane.rs", "wire"),
        ("lib.rs", "connect"),
        ("lib.rs", "send_late_answer"),
        ("machine_call.rs", "call"),
        ("pairing.rs", "close"),
        ("pairing.rs", "run"),
        ("pairing.rs", "start"),
        ("phone_answer.rs", "offer"),
        ("phone_answer.rs", "run"),
    ];

    /// Functions that send on a line handed to them, and how each is reached.
    /// Every place that reaches one is in [`GATED`] or here.
    const HANDED: [(&str, &str, &str); 7] = [
        ("enrollment.rs", "start", "enrollment::start("),
        ("enrollment.rs", "finish", "enrollment::finish("),
        ("missed.rs", "send_late", "send_late("),
        ("phones.rs", "call_lab", "call_lab("),
        ("phones.rs", "sync", ".sync("),
        ("phones.rs", "sync_soon", ".sync_soon("),
        // Sends only on the line that `accepted` gave it.
        ("run_result.rs", "send", ".accepted("),
    ];

    /// What puts bytes on a line.
    const SENDS: [&str; 7] = [
        ".call(",
        ".post_json(",
        "call_lab(",
        ".send_json(",
        ".send_string(",
        ".send_bytes(",
        ".send_form(",
    ];

    /// The product code of one file: no test module and no comment line.
    fn product(text: &str) -> String {
        let mut out = Vec::new();
        let (mut attribute, mut skipping) = (false, false);
        for line in text.lines() {
            if skipping {
                skipping = line != "}";
                continue;
            }
            if line.trim_start().starts_with("//") {
                continue;
            }
            if line.starts_with("#[cfg(test)]") || line.starts_with("#[cfg(all(test") {
                attribute = true;
            } else if attribute && line.contains("mod ") && line.ends_with('{') {
                (attribute, skipping) = (false, true);
                continue;
            } else if !line.starts_with("#[") {
                attribute = false;
            }
            out.push(line);
        }
        out.join("\n") + "\n"
    }

    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                // The vendored script is not ours and is pinned by its hash.
                // A file that the system left here is no source.
                let source = path
                    .extension()
                    .is_some_and(|e| ["rs", "js", "html", "css"].iter().any(|x| e == *x));
                if !source || name.starts_with("vendor") {
                    continue;
                }
                let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
                out.push((name.replace('\\', "/"), text));
            }
        }
    }

    fn folder(name: &str) -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        let mut all = Vec::new();
        walk(&root, &root, &mut all);
        all
    }

    fn sources() -> Vec<(String, String)> {
        let all: Vec<_> = folder("src")
            .into_iter()
            .map(|(n, t)| (n, product(&t)))
            .collect();
        assert!(all.len() > 30, "{}", all.len());
        all
    }

    /// The function around line `at`: its name and its whole text. rustfmt
    /// closes a function with a brace at the indent of its `fn` line.
    fn around(lines: &[&str], at: usize) -> (String, String) {
        let indent = |l: &str| l.len() - l.trim_start().len();
        let start = (0..=at)
            .rev()
            .find(|&i| {
                let l = lines[i].trim_start();
                let head = ["fn ", "pub fn ", "pub(crate) fn ", "async fn "];
                head.iter().any(|h| l.starts_with(h))
                    && (i == at || indent(lines[i]) < indent(lines[at]))
            })
            .unwrap_or_else(|| panic!("no function around {}", lines[at]));
        let close = format!("{}}}", &lines[start][..indent(lines[start])]);
        let end = (start..lines.len())
            .find(|&i| lines[i] == close)
            .unwrap_or(lines.len() - 1);
        let name = lines[start].split("fn ").nth(1).unwrap();
        let name = name.split(['(', '<']).next().unwrap().to_owned();
        (name, lines[start..=end].join("\n"))
    }

    /// Whether `line` holds `needle` as a name of its own: `call_lab(` is not
    /// in `may_call_lab(`.
    fn holds(line: &str, needle: &str) -> bool {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let named = needle.starts_with(word);
        line.match_indices(needle)
            .any(|(at, _)| !(named && line[..at].ends_with(word)))
    }

    /// Each use of `needle` as (file, function, text of the function). A line
    /// that defines what the needle names is not a use.
    fn uses(all: &[(String, String)], needle: &str) -> Vec<(String, String, String)> {
        let definition = format!("fn {}", needle.trim_start_matches('.'));
        let mut out = Vec::new();
        for (file, text) in all {
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if holds(line, needle) && !line.contains(&definition) {
                    let (name, body) = around(&lines, i);
                    out.push((file.clone(), name, body));
                }
            }
        }
        out
    }

    /// The text of each function of `file` named `name`, without a trait's
    /// bare signature.
    fn functions(all: &[(String, String)], file: &str, name: &str) -> Vec<String> {
        let text = &all.iter().find(|(n, _)| n == file).unwrap().1;
        let lines: Vec<&str> = text.lines().collect();
        (0..lines.len())
            .filter(|&i| {
                let l = lines[i].trim_start();
                l.contains(&format!("fn {name}(")) || l.contains(&format!("fn {name}<"))
            })
            .map(|i| around(&lines, i).1)
            .filter(|body| body.contains('{'))
            .collect()
    }

    #[test]
    fn every_function_that_calls_the_lab_asks_the_gate() {
        let all = sources();
        // A new sender is on no list and fails here.
        let reaches = SENDS.iter().copied().chain(HANDED.iter().map(|h| h.2));
        for needle in reaches {
            for (file, name, body) in uses(&all, needle) {
                if HANDED.iter().any(|h| h.0 == file && h.1 == name) {
                    continue;
                }
                let at = (file.as_str(), name.as_str());
                assert!(GATED.contains(&at), "{file}: {name} uses {needle}");
                // The gate is in this very function, before the use.
                let gate = body.find("may_call_lab()");
                assert!(
                    gate.is_some_and(|g| body.find(needle).is_some_and(|u| g < u)),
                    "{file}: {name} does not ask the gate before {needle}"
                );
            }
        }
        // The search finds what it must: an empty one would pass for nothing.
        for needle in [".call(", ".post_json("]
            .into_iter()
            .chain(HANDED.iter().map(|h| h.2))
        {
            assert!(!uses(&all, needle).is_empty(), "nothing uses {needle}");
        }
        // Each gated one is there, and has the gate in its own text.
        for (file, name) in GATED {
            let bodies = functions(&all, file, name);
            assert!(
                bodies.iter().any(|b| b.contains("may_call_lab()")),
                "{file}: {name} does not ask the gate"
            );
        }
        // A name that is let off the gate means one function and no other.
        for (file, name, _) in HANDED {
            assert_eq!(functions(&all, file, name).len(), 1, "{file}: {name}");
        }
        // The commands of the window that use a key.
        let lib = &all.iter().find(|(n, _)| n == "lib.rs").unwrap().1;
        for name in ["reset_enrollment", "phones_remove", "phones_remove_all"] {
            let start = lib.find(&format!("\nfn {name}(")).unwrap();
            let body = &lib[start..start + lib[start..].find("\n}\n").unwrap()];
            assert!(body.contains("!lane.may_call_lab()"), "{name}");
        }
        // The gate is one function, and only `decide` names the lane that
        // passes it.
        for (file, text) in &all {
            if file != "lane.rs" {
                assert!(!text.contains("Lane::Lab"), "{file}");
                assert!(!text.contains("fn may_call_lab"), "{file}");
            }
        }
    }

    #[test]
    fn the_real_store_and_transports_are_made_in_one_gated_place() {
        let all = sources();
        let lib = &all.iter().find(|(n, _)| n == "lib.rs").unwrap().1;
        let start = lib.find("\nfn start_parts(").unwrap();
        let body = &lib[start..start + lib[start..].find("\n}\n").unwrap()];
        let gate = body.find("lane::wire(lane, ").expect("the gate");
        // Joined, so the key store's own pin does not count this file.
        let store = ["system_", "store("].concat();
        for (needle, home) in [
            (store.as_str(), "keystore.rs"),
            ("HttpsLab", "enrollment.rs"),
            ("HttpsMachine", "machine_call.rs"),
        ] {
            for (file, text) in &all {
                let count = text.matches(needle).count();
                match file.as_str() {
                    f if f == home => assert!(count > 0, "{file} {needle}"),
                    "lib.rs" => assert_eq!(count, 1, "{needle}"),
                    _ => assert_eq!(count, 0, "{file} {needle}"),
                }
            }
            assert!(body.find(needle).expect(needle) > gate, "{needle}");
        }
        assert_eq!(lib.matches("start_parts(").count(), 2);
    }

    #[test]
    fn only_two_files_speak_http() {
        let all = sources();
        for (file, text) in &all {
            let http = matches!(file.as_str(), "enrollment.rs" | "machine_call.rs");
            assert_eq!(text.contains("ureq"), http, "{file}");
            for other in [
                "std::net",
                "TcpStream",
                "TcpListener",
                "UdpSocket",
                "reqwest",
                "hyper::",
                "WebviewUrl::External",
            ] {
                assert!(!text.contains(other), "{file}: {other}");
            }
            // The update feed, and nothing else of Velopack's network.
            if file != "updater.rs" {
                assert!(!text.contains("UpdateManager"), "{file}");
                assert!(!text.contains("GithubSource"), "{file}");
            }
        }
        for (file, name, _) in uses(&all, "self.agent") {
            assert!(GATED.contains(&(file.as_str(), name.as_str())), "{file}");
        }
        // The window's pages load nothing from outside.
        let conf = include_str!("../tauri.conf.json");
        assert!(conf.contains("\"csp\": \"default-src 'self'; style-src 'self' 'unsafe-inline'\""));
    }

    #[test]
    fn one_command_writes_the_lane() {
        let all = sources();
        for (file, text) in &all {
            if file != "lane.rs" {
                assert!(!text.contains("lane.json"), "{file}");
                assert!(!text.contains("LANE_FILE"), "{file}");
            }
            let writers = matches!(file.as_str(), "lane.rs" | "files.rs");
            assert_eq!(text.contains("write_new("), writers, "{file}");
            let callers = match file.as_str() {
                "lane.rs" | "lib.rs" => 1,
                _ => 0,
            };
            assert_eq!(text.matches("record_choice(").count(), callers, "{file}");
        }
        let calls = uses(&all, ".record_choice(");
        assert_eq!(calls.len(), 1);
        assert_eq!(
            (calls[0].0.as_str(), calls[0].1.as_str()),
            ("lib.rs", "choose_lane")
        );
        assert!(calls[0].2.contains("window.label() != \"main\""));
        // In the pages, only the question's own script asks for it.
        for (file, text) in folder("ui") {
            assert_eq!(text.contains("choose_lane"), file == "lane.js", "{file}");
        }
        // The Terminal's pipe has no word for it.
        for (file, text) in folder("../../crates/pipe/src") {
            assert!(!text.contains("lane.json"), "{file}");
            assert!(!text.contains("choose_lane"), "{file}");
        }
    }

    #[test]
    fn the_status_page_asks_with_no_default() {
        let page = include_str!("../ui/index.html").replace("\r\n", "\n");
        let script = include_str!("../ui/lane.js").replace("\r\n", "\n");
        let local = "<button id=\"lane-local\" type=\"button\" class=\"quiet\">Keep this Mac local</button>";
        let lab = "<button id=\"lane-lab\" type=\"button\" class=\"quiet\">Connect this Mac to the Lab</button>";
        assert!(page.contains("<p>Do not connect a machine that belongs to an employer.</p>"));
        assert!(page.find(local).unwrap() < page.find(lab).unwrap());
        assert!(page.contains("<div id=\"lane-ask\" class=\"card\" hidden>"));
        assert!(page.contains("<script src=\"lane.js\"></script>"));
        // Nothing takes the focus, presses a button or waits to choose.
        assert!(!page.contains("autofocus"));
        for never in [
            "focus(",
            ".click(",
            "setTimeout",
            "innerHTML",
            "insertAdjacentHTML",
        ] {
            assert!(!script.contains(never), "{never}");
        }
        assert!(script.contains("if (!event.isTrusted) return;"));
        assert!(script.contains(
            "'This machine is local only. To connect it to the Lab, quit the Agent, remove lane.json from the Agent home and start it again.'"
        ));
        assert!(script.contains("line.textContent = v.state === 'local' ? LOCAL"));
    }
}
