//! Runs enrollment for the window: start, show the code, wait for approval.
//!
//! The window asks for the state every second through `enrollment_status`;
//! the network work runs on its own thread so the window never blocks. A reset
//! or a new start bumps the generation, and an older waiting thread stops.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

use crate::enrollment::{self, FinishStatus, LabTransport, FINISH_POLL_SECONDS};
use crate::identity::KeyStore;
use crate::keystore::STORE_NAME;
use crate::lane::{Lane, LOCAL_ONLY};

/// What the Status view shows. camelCase for the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EnrollView {
    NotEnrolled,
    Starting,
    Waiting {
        code: String,
        expires_at: String,
    },
    Enrolled {
        name: String,
        machine_id: String,
    },
    Expired,
    Failed {
        reason: String,
    },
    /// The machine has a record, and the key store did not give its key. The
    /// key is not known to be gone, so nothing may write over it.
    KeyUnread {
        reason: String,
    },
    LocalOnly {
        reason: String,
    },
}

/// What the Status view says when the key of an enrolled machine could not
/// be read. The error's own words hold no key (`keystore.rs`).
fn key_unread(e: &str) -> EnrollView {
    EnrollView::KeyUnread {
        reason: format!("its key could not be read from {STORE_NAME}: {e}"),
    }
}

/// A local lane: no enrollment, and no key is read.
fn local_only() -> EnrollView {
    EnrollView::LocalOnly {
        reason: LOCAL_ONLY.to_owned(),
    }
}

/// The tray's words for a machine with no line to the Lab. An enrolled
/// machine whose key could not be read is not "not enrolled".
pub fn tray_words(view: Option<&EnrollView>) -> &'static str {
    match view {
        Some(EnrollView::KeyUnread { .. }) => "Machine key not readable",
        _ => "Not enrolled",
    }
}

/// The codes last 10 minutes; stop asking a little after that.
const MAX_FINISH_POLLS: u32 = (11 * 60) / FINISH_POLL_SECONDS as u32;

pub struct EnrollFlow {
    lane: Lane,
    home: PathBuf,
    store: Arc<dyn KeyStore>,
    lab: Arc<dyn LabTransport>,
    view: Mutex<EnrollView>,
    generation: AtomicU64,
    poll_every: Duration,
    on_enrolled: Mutex<Option<OnEnrolled>>,
}

/// Called once a code is approved and the machine id is saved.
pub type OnEnrolled = Box<dyn Fn() + Send + Sync>;

impl EnrollFlow {
    pub fn new(
        lane: Lane,
        home: PathBuf,
        store: Arc<dyn KeyStore>,
        lab: Arc<dyn LabTransport>,
    ) -> Arc<Self> {
        // The key is read only for a machine that has a record, so one that
        // never enrolled does not touch the key store.
        let view = match enrollment::load_machine(&home) {
            _ if !lane.may_call_lab() => local_only(),
            Some(m) => match store.load() {
                Ok(Some(_)) => EnrollView::Enrolled {
                    name: m.name,
                    machine_id: m.machine_id,
                },
                Ok(None) => EnrollView::NotEnrolled,
                Err(e) => key_unread(&e),
            },
            None => EnrollView::NotEnrolled,
        };
        Arc::new(Self {
            lane,
            home,
            store,
            lab,
            view: Mutex::new(view),
            generation: AtomicU64::new(0),
            poll_every: Duration::from_secs(FINISH_POLL_SECONDS),
            on_enrolled: Mutex::new(None),
        })
    }

    #[cfg(test)]
    fn with_poll(mut self: Arc<Self>, every: Duration) -> Arc<Self> {
        Arc::get_mut(&mut self).unwrap().poll_every = every;
        self
    }

    /// Sets what runs after an approval (the app starts the connection).
    pub fn set_on_enrolled(&self, f: OnEnrolled) {
        *self.on_enrolled.lock().unwrap() = Some(f);
    }

    pub fn view(&self) -> EnrollView {
        self.view.lock().unwrap().clone()
    }

    fn set(&self, generation: u64, view: EnrollView) -> bool {
        if self.generation.load(Ordering::SeqCst) != generation {
            return false;
        }
        *self.view.lock().unwrap() = view;
        true
    }

    /// Starts enrollment on a new thread. Does nothing while a code is live
    /// or the machine is enrolled; reset first to enroll again.
    pub fn start(self: &Arc<Self>) -> EnrollView {
        if !self.lane.may_call_lab() {
            return local_only();
        }
        {
            let mut view = self.view.lock().unwrap();
            if matches!(
                *view,
                EnrollView::Starting | EnrollView::Waiting { .. } | EnrollView::Enrolled { .. }
            ) {
                return view.clone();
            }
            *view = EnrollView::Starting;
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let me = Arc::clone(self);
        std::thread::spawn(move || me.run(generation));
        EnrollView::Starting
    }

    fn run(&self, generation: u64) {
        if !self.lane.may_call_lab() {
            return;
        }
        let fail = |reason: String| {
            self.set(generation, EnrollView::Failed { reason });
        };
        // An enrolled machine whose key can be read again (after a Deny, a
        // locked Keychain or a failed read of Credential Manager) is still
        // enrolled. A new key takes a Reset.
        if let Some(record) = enrollment::load_machine(&self.home) {
            match self.store.load() {
                Ok(Some(_)) => {
                    let shown = self.set(
                        generation,
                        EnrollView::Enrolled {
                            name: record.name,
                            machine_id: record.machine_id,
                        },
                    );
                    if shown {
                        if let Some(f) = self.on_enrolled.lock().unwrap().as_ref() {
                            f();
                        }
                    }
                    return;
                }
                // The store says that the key is gone, so the record names a
                // machine that this one can no longer be. It goes before a new
                // key comes: a record always belongs to the key beside it.
                Ok(None) => {
                    if let Err(e) = enrollment::forget_machine(&self.home) {
                        return fail(format!("the old machine id could not be removed: {e}"));
                    }
                }
                Err(e) => {
                    self.set(generation, key_unread(&e));
                    return;
                }
            }
        }
        let key = match enrollment::fresh_key(self.store.as_ref()) {
            Ok(k) => k,
            Err(e) => {
                return fail(format!(
                    "the key could not be read or saved in {STORE_NAME}: {e}"
                ))
            }
        };
        let started = match enrollment::start(self.lab.as_ref(), &key, enrollment::now_ms()) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        if !self.set(
            generation,
            EnrollView::Waiting {
                code: started.code.clone(),
                expires_at: started.expires_at.clone(),
            },
        ) {
            return;
        }
        for _ in 0..MAX_FINISH_POLLS {
            std::thread::sleep(self.poll_every);
            if self.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            match enrollment::finish(
                self.lab.as_ref(),
                &key,
                &started.enrollment_id,
                enrollment::now_ms(),
            ) {
                Ok(FinishStatus::Pending) => continue,
                // A network blip: keep asking until the code runs out.
                Err(_) => continue,
                Ok(FinishStatus::Expired) => {
                    self.set(generation, EnrollView::Expired);
                    return;
                }
                Ok(FinishStatus::Approved(record)) => {
                    if let Err(e) = enrollment::save_machine(&self.home, &record) {
                        return fail(format!("the machine id could not be saved: {e}"));
                    }
                    let shown = self.set(
                        generation,
                        EnrollView::Enrolled {
                            name: record.name,
                            machine_id: record.machine_id,
                        },
                    );
                    if shown {
                        if let Some(f) = self.on_enrolled.lock().unwrap().as_ref() {
                            f();
                        }
                    }
                    return;
                }
            }
        }
        self.set(generation, EnrollView::Expired);
    }

    /// Wipes the key and the machine id, and stops any wait in progress.
    pub fn reset(&self) -> EnrollView {
        if !self.lane.may_call_lab() {
            return local_only();
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        let view = match enrollment::reset(self.store.as_ref(), &self.home) {
            Ok(()) => EnrollView::NotEnrolled,
            Err(e) => EnrollView::Failed {
                reason: format!("reset did not finish: {e}"),
            },
        };
        *self.view.lock().unwrap() = view.clone();
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enrollment::MachineRecord;
    use crate::identity::MemoryStore;
    use serde_json::{json, Value};
    use std::fs;

    struct ScriptLab(Mutex<Vec<(u16, Value)>>);
    impl LabTransport for ScriptLab {
        fn post_json(&self, _p: &str, _b: &Value) -> Result<(u16, Value), String> {
            let mut s = self.0.lock().unwrap();
            if s.len() > 1 {
                Ok(s.remove(0))
            } else {
                s.first().cloned().ok_or_else(|| "down".into())
            }
        }
    }

    fn flow(name: &str, script: Vec<(u16, Value)>) -> (Arc<EnrollFlow>, PathBuf, Arc<MemoryStore>) {
        let home = std::env::temp_dir().join(format!("626labs-flow-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let store = Arc::new(MemoryStore::default());
        let f = EnrollFlow::new(
            Lane::Lab,
            home.clone(),
            store.clone(),
            Arc::new(ScriptLab(Mutex::new(script))),
        )
        .with_poll(Duration::from_millis(5));
        (f, home, store)
    }

    fn wait_for(f: &EnrollFlow, done: impl Fn(&EnrollView) -> bool) -> EnrollView {
        for _ in 0..400 {
            let v = f.view();
            if done(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        f.view()
    }

    fn started() -> (u16, Value) {
        (
            201,
            json!({"enrollmentId": "enr_1", "code": "ABCD-2345", "expiresAt": "2027-01-15T08:10:00.000Z"}),
        )
    }

    #[test]
    fn shows_the_code_then_saves_the_machine_on_approval() {
        let (f, home, store) = flow(
            "approve",
            vec![
                started(),
                (202, json!({})),
                (202, json!({})),
                (200, json!({"machineId": "m_Neb1", "name": "Neb"})),
            ],
        );
        assert_eq!(f.view(), EnrollView::NotEnrolled);
        let hooked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hooked.clone();
        f.set_on_enrolled(Box::new(move || {
            h.fetch_add(1, Ordering::SeqCst);
        }));
        f.start();
        let v = wait_for(&f, |v| matches!(v, EnrollView::Enrolled { .. }));
        // The app's hook (start the connection) runs once, right after.
        for _ in 0..200 {
            if hooked.load(Ordering::SeqCst) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(hooked.load(Ordering::SeqCst), 1);
        assert_eq!(
            v,
            EnrollView::Enrolled {
                name: "Neb".into(),
                machine_id: "m_Neb1".into()
            }
        );
        assert!(store.load().unwrap().is_some());
        assert_eq!(
            enrollment::load_machine(&home).map(|m| m.machine_id),
            Some("m_Neb1".into())
        );
        // A second start while enrolled does nothing.
        assert!(matches!(f.start(), EnrollView::Enrolled { .. }));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn an_expired_code_shows_expired() {
        let (f, home, _) = flow(
            "expired",
            vec![started(), (410, json!({"status": "expired"}))],
        );
        f.start();
        assert_eq!(
            wait_for(&f, |v| *v == EnrollView::Expired),
            EnrollView::Expired
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_refused_start_shows_the_reason() {
        let (f, home, _) = flow(
            "refused",
            vec![(429, json!({"error": "Too many codes waiting."}))],
        );
        f.start();
        let v = wait_for(&f, |v| matches!(v, EnrollView::Failed { .. }));
        assert_eq!(
            v,
            EnrollView::Failed {
                reason: "the Lab answered 429: Too many codes waiting.".into()
            }
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn reset_stops_the_wait_and_wipes_key_and_id() {
        let (f, home, store) = flow("reset", vec![started(), (202, json!({}))]);
        f.start();
        wait_for(&f, |v| matches!(v, EnrollView::Waiting { .. }));
        assert_eq!(f.reset(), EnrollView::NotEnrolled);
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(
            f.view(),
            EnrollView::NotEnrolled,
            "the old wait must not overwrite the reset"
        );
        assert!(store.load().unwrap().is_none());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn starts_enrolled_only_with_both_the_id_and_the_key() {
        let home = std::env::temp_dir().join(format!("626labs-flow-boot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let record = MachineRecord {
            machine_id: "m_1".into(),
            name: "Neb".into(),
            enrolled_at_ms: 1,
        };
        enrollment::save_machine(&home, &record).unwrap();
        let lab: Arc<dyn LabTransport> = Arc::new(ScriptLab(Mutex::new(vec![])));
        let empty = Arc::new(MemoryStore::default());
        assert_eq!(
            EnrollFlow::new(Lane::Lab, home.clone(), empty.clone(), lab.clone()).view(),
            EnrollView::NotEnrolled
        );
        enrollment::fresh_key(empty.as_ref()).unwrap();
        assert!(matches!(
            EnrollFlow::new(Lane::Lab, home.clone(), empty, lab).view(),
            EnrollView::Enrolled { .. }
        ));
        let _ = fs::remove_dir_all(&home);
    }

    /// A Deny, a locked Keychain, a failed read of Credential Manager or no
    /// one to ask must never put a new key over the enrolled one.
    #[test]
    fn a_failed_read_never_leads_to_a_new_key() {
        use crate::identity::{MachineKey, MachineStore};
        use crate::keystore::MemorySecrets;

        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let store = Arc::new(MachineStore::new(secrets.clone()));
        store.save(&MachineKey::from_seed([9; 32])).unwrap();
        let before = secrets.entries.lock().unwrap().clone();
        *secrets.read_fails.lock().unwrap() = Some("denied".into());
        // A Lab with no answer: a call would show as another reason.
        let lab: Arc<dyn LabTransport> = Arc::new(ScriptLab(Mutex::new(vec![])));

        // With no record: Enroll fails, and writes nothing.
        let home = dir.path().join("home");
        let f = EnrollFlow::new(Lane::Lab, home.clone(), store.clone(), lab.clone());
        assert_eq!(f.view(), EnrollView::NotEnrolled);
        f.start();
        let v = wait_for(&f, |v| matches!(v, EnrollView::Failed { .. }));
        assert_eq!(
            v,
            EnrollView::Failed {
                reason: format!("the key could not be read or saved in {STORE_NAME}: denied")
            }
        );
        assert_eq!(secrets.writes.load(Ordering::SeqCst), 1);

        // With the record of an enrolled machine: the view says so from the
        // start, and Enroll changes neither the key nor the record.
        let record = MachineRecord {
            machine_id: "m_1".into(),
            name: "Neb".into(),
            enrolled_at_ms: 1,
        };
        enrollment::save_machine(&home, &record).unwrap();
        let f = EnrollFlow::new(Lane::Lab, home.clone(), store, lab);
        let unread = EnrollView::KeyUnread {
            reason: format!("its key could not be read from {STORE_NAME}: denied"),
        };
        assert_eq!(f.view(), unread);
        let hooked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hooked.clone();
        f.set_on_enrolled(Box::new(move || {
            h.fetch_add(1, Ordering::SeqCst);
        }));
        let reads = secrets.reads.load(Ordering::SeqCst);
        f.start();
        // The view goes through "starting" and comes back after one more read.
        for _ in 0..400 {
            if secrets.reads.load(Ordering::SeqCst) > reads && f.view() == unread {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(secrets.reads.load(Ordering::SeqCst) > reads);
        assert_eq!(f.view(), unread);
        assert!(enrollment::fresh_key(&MachineStore::new(secrets.clone())).is_err());
        assert_eq!(secrets.writes.load(Ordering::SeqCst), 1);
        assert_eq!(*secrets.entries.lock().unwrap(), before);
        assert_eq!(enrollment::load_machine(&home), Some(record));
        assert_eq!(hooked.load(Ordering::SeqCst), 0);

        // Readable again: the same machine, with the same key.
        *secrets.read_fails.lock().unwrap() = None;
        f.start();
        let v = wait_for(&f, |v| matches!(v, EnrollView::Enrolled { .. }));
        assert_eq!(
            v,
            EnrollView::Enrolled {
                name: "Neb".into(),
                machine_id: "m_1".into()
            }
        );
        for _ in 0..200 {
            if hooked.load(Ordering::SeqCst) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(hooked.load(Ordering::SeqCst), 1);
        assert_eq!(secrets.writes.load(Ordering::SeqCst), 1);
        assert_eq!(*secrets.entries.lock().unwrap(), before);
    }

    /// A record with no key names a machine that this one can no longer be.
    /// It goes when a new key comes, so a code that runs out never leaves
    /// the old id beside the new key.
    #[test]
    fn a_lost_key_takes_its_machine_record_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let record = MachineRecord {
            machine_id: "m_old".into(),
            name: "Neb".into(),
            enrolled_at_ms: 1,
        };
        enrollment::save_machine(&home, &record).unwrap();
        let store = Arc::new(MemoryStore::default());
        let lab: Arc<dyn LabTransport> = Arc::new(ScriptLab(Mutex::new(vec![
            started(),
            (410, json!({"status": "expired"})),
        ])));
        let f = EnrollFlow::new(Lane::Lab, home.clone(), store.clone(), lab.clone())
            .with_poll(Duration::from_millis(5));
        assert_eq!(f.view(), EnrollView::NotEnrolled);
        // Nothing goes at a start: only a person's Enroll removes the record.
        assert_eq!(enrollment::load_machine(&home), Some(record));

        f.start();
        assert_eq!(
            wait_for(&f, |v| *v == EnrollView::Expired),
            EnrollView::Expired
        );
        assert!(store.load().unwrap().is_some(), "the new key is saved");
        assert_eq!(enrollment::load_machine(&home), None);

        // The next start of the Agent does not take the new key for the old
        // machine's.
        let again = EnrollFlow::new(Lane::Lab, home, store, lab);
        assert_eq!(again.view(), EnrollView::NotEnrolled);
    }

    #[test]
    fn a_machine_with_no_record_never_reads_the_key_store() {
        use crate::identity::MachineStore;
        use crate::keystore::MemorySecrets;

        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemorySecrets::default());
        let f = EnrollFlow::new(
            Lane::Lab,
            dir.path().to_owned(),
            Arc::new(MachineStore::new(secrets.clone())),
            Arc::new(ScriptLab(Mutex::new(vec![]))),
        );
        assert_eq!(f.view(), EnrollView::NotEnrolled);
        assert_eq!(secrets.reads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_tray_does_not_call_an_unread_key_not_enrolled() {
        let unread = EnrollView::KeyUnread { reason: "x".into() };
        assert_eq!(tray_words(Some(&unread)), "Machine key not readable");
        assert_eq!(tray_words(Some(&EnrollView::NotEnrolled)), "Not enrolled");
        assert_eq!(tray_words(None), "Not enrolled");
    }

    /// A state with no case in the window would leave its last words up.
    #[test]
    fn the_window_has_words_for_every_state() {
        let page = include_str!("../ui/enroll.js");
        for state in [
            "notEnrolled",
            "starting",
            "waiting",
            "enrolled",
            "expired",
            "failed",
            "keyUnread",
            "localOnly",
        ] {
            assert_eq!(
                page.matches(&format!("case '{state}':")).count(),
                1,
                "{state}"
            );
        }
        // Only a reset removes the key, and the unread state says so.
        let unread = &page[page.find("case 'keyUnread':").unwrap()..];
        let unread = &unread[..unread.find("break;").unwrap()];
        assert!(unread.contains("a reset removes the key for good"));
        assert!(unread.contains("start.textContent = 'Try again'"));
        assert!(include_str!("../ui/settings.js").contains("v.state === 'keyUnread'"));
    }

    #[test]
    fn the_window_sees_camel_case() {
        let v = EnrollView::Waiting {
            code: "ABCD-2345".into(),
            expires_at: "x".into(),
        };
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            json!({"state": "waiting", "code": "ABCD-2345", "expiresAt": "x"})
        );
        let v = EnrollView::KeyUnread { reason: "x".into() };
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            json!({"state": "keyUnread", "reason": "x"})
        );
    }
}
