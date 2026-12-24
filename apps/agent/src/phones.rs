//! The paired phones (docs/phone-approvals.md, sections 4 and 6).
//!
//! phones.json in the Agent home holds an id, a name, two public keys, the
//! date and whether the phone is suspended. No secret goes in it: the key that
//! seals requests for a phone is in the system's key store (`keystore.rs`:
//! Windows Credential Manager, or the macOS login Keychain).
//!
//! Only `pairing.rs` adds a phone, after the person compared the digits here.
//! The Lab can suspend a phone, because that only takes power away. It cannot
//! bring one back: a new pairing at this keyboard does that.
//!
//! # Fail closed
//!
//! A file that cannot be read, or that holds any entry that fails the checks,
//! loads as no phones plus a `damaged` flag. A file made for another machine
//! id (an earlier enrollment) loads as no phones: its phones signed for that
//! id, so no answer of theirs could be good here.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::activity_log::{ActivityLog, CommandId, Event};
use crate::keystore::{SecretStore, STORE_NAME};
use crate::machine_call::MachineTransport;
use crate::phone_crypto::{name_ok, phone_id_ok, public_key_b64};

pub const FILE: &str = "phones.json";
const VERSION: u32 = 1;
/// At most this many paired phones. The Lab answers for 20 at once.
pub const MAX_PHONES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub approval_key: String,
    pub lab_key: String,
    pub paired_at_ms: u64,
    /// The Lab said that the owner revoked it. Only a new pairing clears this.
    pub suspended: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoreFile {
    version: u32,
    machine_id: String,
    phones: Vec<Phone>,
}

/// A phone as the window sees it. The keys stay in the Agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewPhone {
    pub id: String,
    pub name: String,
    pub paired_at_ms: u64,
    pub suspended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhonesView {
    pub phones: Vec<ViewPhone>,
    /// The file exists but could not be trusted, so no phone is live.
    pub damaged: bool,
}

/// Where the seal keys live. Tests use [`MemorySealKeys`].
pub trait SealKeys: Send + Sync {
    fn load(&self, phone_id: &str) -> Result<Option<[u8; 32]>, String>;
    fn save(&self, phone_id: &str, key: &[u8; 32]) -> Result<(), String>;
    /// Deleting a missing key is not an error.
    fn delete(&self, phone_id: &str) -> Result<(), String>;
}

/// The seal keys as entries of a secret store, `phone-seal-<id>` each.
pub struct SealStore(Arc<dyn SecretStore>);

impl SealStore {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self(secrets)
    }

    fn account(phone_id: &str) -> String {
        format!("phone-seal-{phone_id}")
    }
}

impl SealKeys for SealStore {
    fn load(&self, phone_id: &str) -> Result<Option<[u8; 32]>, String> {
        let text = self.0.get(&Self::account(phone_id))?;
        Ok(text.and_then(|t| B64.decode(t.trim()).ok()?.try_into().ok()))
    }

    fn save(&self, phone_id: &str, key: &[u8; 32]) -> Result<(), String> {
        self.0.set(&Self::account(phone_id), &B64.encode(key))
    }

    fn delete(&self, phone_id: &str) -> Result<(), String> {
        self.0.delete(&Self::account(phone_id))
    }
}

/// In memory, for tests.
#[derive(Default)]
pub struct MemorySealKeys(Mutex<std::collections::HashMap<String, [u8; 32]>>);

impl SealKeys for MemorySealKeys {
    fn load(&self, phone_id: &str) -> Result<Option<[u8; 32]>, String> {
        Ok(self.0.lock().unwrap().get(phone_id).copied())
    }
    fn save(&self, phone_id: &str, key: &[u8; 32]) -> Result<(), String> {
        self.0.lock().unwrap().insert(phone_id.to_owned(), *key);
        Ok(())
    }
    fn delete(&self, phone_id: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(phone_id);
        Ok(())
    }
}

/// Calls one of the Lab's phone actions. The answer is the parsed `result`.
/// A refusal is its status only (0 when there was no usable answer), because
/// the Lab's text never reaches the window.
pub fn call_lab(lab: &dyn MachineTransport, action: &str, body: &Value) -> Result<Value, u16> {
    match lab.call(action, body) {
        Ok((200, json)) => json
            .get("result")
            .and_then(Value::as_str)
            .and_then(|t| serde_json::from_str(t).ok())
            .ok_or(0),
        Ok((status, _)) => Err(status),
        Err(_) => Err(0),
    }
}

fn phone_ok(p: &Phone) -> bool {
    let key_ok = |k: &str| {
        B64.decode(k)
            .ok()
            .and_then(|der| public_key_b64(&der))
            .is_some_and(|again| again == k)
    };
    phone_id_ok(&p.id)
        && name_ok(&p.name)
        && key_ok(&p.approval_key)
        && key_ok(&p.lab_key)
        && p.approval_key != p.lab_key
}

#[derive(Default)]
struct Loaded {
    phones: Vec<Phone>,
    damaged: bool,
}

fn load(home: &Path, machine_id: &str) -> Loaded {
    let damaged = || Loaded {
        phones: Vec::new(),
        damaged: true,
    };
    let text = match fs::read_to_string(home.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::default(),
        Err(_) => return damaged(),
    };
    let Ok(file) = serde_json::from_str::<StoreFile>(&text) else {
        return damaged();
    };
    let ids: HashSet<&str> = file.phones.iter().map(|p| p.id.as_str()).collect();
    if file.version != VERSION
        || file.phones.len() > MAX_PHONES
        || ids.len() != file.phones.len()
        || !file.phones.iter().all(phone_ok)
    {
        return damaged();
    }
    if machine_id.is_empty() || file.machine_id != machine_id {
        return Loaded::default();
    }
    Loaded {
        phones: file.phones,
        damaged: false,
    }
}

fn write_atomic(home: &Path, machine_id: &str, phones: &[Phone]) -> io::Result<()> {
    let file = StoreFile {
        version: VERSION,
        machine_id: machine_id.to_owned(),
        phones: phones.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(io::Error::other)?;
    crate::files::make_dir(home)?;
    let tmp = home.join("phones.json.tmp");
    crate::files::write(&tmp, text)?;
    fs::rename(&tmp, home.join(FILE))
}

/// Gives the machine id now, empty when not enrolled.
pub type MachineId = Box<dyn Fn() -> String + Send + Sync>;

/// The one owner of phones.json and the seal keys.
pub struct Phones {
    home: PathBuf,
    keys: Arc<dyn SealKeys>,
    machine_id: MachineId,
    log: Option<Arc<ActivityLog>>,
    /// Held for each read and write of the file.
    file: Mutex<()>,
    syncing: AtomicBool,
}

impl Phones {
    pub fn new(
        home: PathBuf,
        keys: Arc<dyn SealKeys>,
        machine_id: MachineId,
        log: Option<Arc<ActivityLog>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            home,
            keys,
            machine_id,
            log,
            file: Mutex::new(()),
            syncing: AtomicBool::new(false),
        })
    }

    pub fn machine_id(&self) -> String {
        (self.machine_id)()
    }

    fn record(&self, event: Event) {
        if let Some(log) = &self.log {
            log.record(&event);
        }
    }

    pub fn view(&self) -> PhonesView {
        let _file = self.file.lock().unwrap();
        let l = load(&self.home, &self.machine_id());
        PhonesView {
            damaged: l.damaged,
            phones: l
                .phones
                .into_iter()
                .map(|p| ViewPhone {
                    id: p.id,
                    name: p.name,
                    paired_at_ms: p.paired_at_ms,
                    suspended: p.suspended,
                })
                .collect(),
        }
    }

    /// Saves a phone the person just confirmed. The same phone again replaces
    /// its old pin and key, and is no longer suspended. The reason of a
    /// failure is a phrase that fits after "The phone was not saved:".
    pub fn add(&self, machine_id: &str, phone: Phone, seal_key: &[u8; 32]) -> Result<(), String> {
        let _file = self.file.lock().unwrap();
        if machine_id.is_empty() || machine_id != self.machine_id() {
            return Err("this machine was enrolled again meanwhile".into());
        }
        if !phone_ok(&phone) {
            return Err("it sent something that is not valid".into());
        }
        let mut phones = load(&self.home, machine_id).phones;
        phones.retain(|p| p.id != phone.id);
        if phones.len() >= MAX_PHONES {
            return Err(format!(
                "there are {MAX_PHONES} phones already, so remove one first"
            ));
        }
        let id = phone.id.clone();
        phones.push(phone);
        // The key first: a pin with no key, or an old one, would not work.
        self.keys
            .save(&id, seal_key)
            .map_err(|_| format!("its key could not be saved in {STORE_NAME}"))?;
        if write_atomic(&self.home, machine_id, &phones).is_err() {
            let _ = self.keys.delete(&id);
            return Err("phones.json could not be saved".into());
        }
        self.record(Event::PhonePaired(CommandId::new(&id)));
        Ok(())
    }

    /// Removes one phone. The pin goes first: without it no answer is good,
    /// whatever becomes of the key.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _file = self.file.lock().unwrap();
        let machine_id = self.machine_id();
        let mut phones = load(&self.home, &machine_id).phones;
        let before = phones.len();
        phones.retain(|p| p.id != id);
        if phones.len() == before {
            return Ok(());
        }
        write_atomic(&self.home, &machine_id, &phones)
            .map_err(|_| "The phone was not removed: phones.json could not be saved.")?;
        self.record(Event::PhoneRemoved(CommandId::new(id)));
        self.keys
            .delete(id)
            .map_err(|_| format!("The phone is removed, but its key stays in {STORE_NAME}."))
    }

    /// Removes every phone and the file itself, also a damaged one or one from
    /// an earlier enrollment. Seal keys go as far as the file names them.
    pub fn remove_all(&self) -> Result<(), String> {
        let _file = self.file.lock().unwrap();
        let path = self.home.join(FILE);
        let named: Vec<String> = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<StoreFile>(&t).ok())
            .map(|f| f.phones.into_iter().map(|p| p.id).collect())
            .unwrap_or_default();
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("phones.json could not be deleted.".into()),
        }
        for id in named.iter().filter(|id| phone_id_ok(id)) {
            let _ = self.keys.delete(id);
            self.record(Event::PhoneRemoved(CommandId::new(id)));
        }
        Ok(())
    }

    /// Each phone that may answer, with the key that seals its copies. A phone
    /// whose key is missing is left out.
    pub fn seal_keys(&self) -> Vec<(String, [u8; 32])> {
        let _file = self.file.lock().unwrap();
        load(&self.home, &self.machine_id())
            .phones
            .into_iter()
            .filter(|p| !p.suspended)
            .filter_map(|p| Some((p.id.clone(), self.keys.load(&p.id).ok()??)))
            .collect()
    }

    /// The key that must have signed an answer from this phone. `None` when
    /// the phone is not paired with this machine id, or is suspended.
    pub fn approval_key(&self, machine_id: &str, id: &str) -> Option<String> {
        let _file = self.file.lock().unwrap();
        if machine_id != self.machine_id() {
            return None;
        }
        load(&self.home, machine_id)
            .phones
            .into_iter()
            .find(|p| p.id == id && !p.suspended)
            .map(|p| p.approval_key)
    }

    pub fn suspend_one(&self, id: &str) {
        self.suspend(&HashSet::from([id]));
    }

    /// Marks phones as suspended. Only `add` clears the mark.
    fn suspend(&self, ids: &HashSet<&str>) {
        let _file = self.file.lock().unwrap();
        let machine_id = self.machine_id();
        let mut phones = load(&self.home, &machine_id).phones;
        let mut changed = Vec::new();
        for p in &mut phones {
            if !p.suspended && ids.contains(p.id.as_str()) {
                p.suspended = true;
                changed.push(p.id.clone());
            }
        }
        if !changed.is_empty() && write_atomic(&self.home, &machine_id, &phones).is_ok() {
            for id in changed {
                self.record(Event::PhoneSuspended(CommandId::new(&id)));
            }
        }
    }

    /// Asks the Lab which paired phones the owner revoked, and suspends those.
    /// Anything else in the answer, and any failure, changes nothing.
    pub fn sync(&self, lab: &dyn MachineTransport) {
        let ids: Vec<String> = self
            .view()
            .phones
            .into_iter()
            .filter(|p| !p.suspended)
            .map(|p| p.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let Ok(answer) = call_lab(lab, "phone_status", &json!({ "phoneIds": ids })) else {
            return;
        };
        let revoked: HashSet<&str> = answer
            .get("suspended")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        self.suspend(&revoked);
    }

    /// `sync` on its own thread, one at a time, so a slow Lab never holds up
    /// the connection loop.
    pub fn sync_soon(self: &Arc<Self>, lab: Arc<dyn MachineTransport>) {
        if self.syncing.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            me.sync(lab.as_ref());
            me.syncing.store(false, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone_crypto::vectors;

    const M: &str = "machine_1";

    struct Rig {
        dir: tempfile::TempDir,
        keys: Arc<MemorySealKeys>,
        machine: Arc<Mutex<String>>,
        phones: Arc<Phones>,
    }

    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let keys = Arc::new(MemorySealKeys::default());
        let machine = Arc::new(Mutex::new(M.to_owned()));
        let m2 = Arc::clone(&machine);
        let phones = Phones::new(
            dir.path().to_owned(),
            keys.clone(),
            Box::new(move || m2.lock().unwrap().clone()),
            None,
        );
        Rig {
            dir,
            keys,
            machine,
            phones,
        }
    }

    fn phone(id: &str) -> Phone {
        let v = vectors::pairing(0);
        Phone {
            id: id.into(),
            name: "Fold".into(),
            approval_key: vectors::text(&v, "approvalKey").into(),
            lab_key: vectors::text(&v, "labKey").into(),
            paired_at_ms: 5,
            suspended: false,
        }
    }

    /// A Lab that answers phone_status with a fixed status and text.
    struct Lab(u16, &'static str, Mutex<Vec<Value>>);
    impl MachineTransport for Lab {
        fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
            assert_eq!(tool, "phone_status");
            self.2.lock().unwrap().push(body.clone());
            Ok((self.0, json!({ "result": self.1 })))
        }
    }
    fn lab(status: u16, text: &'static str) -> Lab {
        Lab(status, text, Mutex::new(Vec::new()))
    }

    #[test]
    fn a_phone_is_kept_with_no_secret_in_the_file() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        let text = fs::read_to_string(r.dir.path().join(FILE)).unwrap();
        assert!(text.contains("\"approvalKey\""));
        assert!(!text.contains(&B64.encode([7u8; 32])));
        assert_eq!(r.keys.load("p1").unwrap(), Some([7; 32]));
        let shown = serde_json::to_string(&r.phones.view()).unwrap();
        assert!(shown.contains("Fold") && !shown.contains("Key"), "{shown}");
    }

    /// The entry names are the ones Windows has had from the start, and a
    /// read that fails writes nothing and leaves the phone out.
    #[test]
    fn a_seal_key_is_the_entry_phone_seal_id() {
        let secrets = Arc::new(crate::keystore::MemorySecrets::default());
        let dir = tempfile::tempdir().unwrap();
        let p = Phones::new(
            dir.path().to_owned(),
            Arc::new(SealStore::new(secrets.clone())),
            Box::new(|| M.into()),
            None,
        );
        p.add(M, phone("p1"), &[7; 32]).unwrap();
        assert_eq!(
            secrets.entries.lock().unwrap().get("phone-seal-p1"),
            Some(&B64.encode([7u8; 32]))
        );
        assert_eq!(p.seal_keys(), [("p1".to_owned(), [7u8; 32])]);
        *secrets.read_fails.lock().unwrap() = Some("denied".into());
        assert!(p.seal_keys().is_empty());
        assert_eq!(secrets.writes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_removed_phone_loses_its_pin_and_its_key() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        r.phones.add(M, phone("p2"), &[8; 32]).unwrap();
        r.phones.remove("p1").unwrap();
        r.phones.remove("nobody").unwrap();
        let left: Vec<String> = r.phones.view().phones.into_iter().map(|p| p.id).collect();
        assert_eq!(left, ["p2"]);
        assert_eq!(r.keys.load("p1").unwrap(), None);
        r.phones.remove_all().unwrap();
        r.phones.remove_all().unwrap();
        assert_eq!(r.keys.load("p2").unwrap(), None);
        assert!(!r.dir.path().join(FILE).exists());
    }

    #[test]
    fn the_lab_can_suspend_and_only_a_new_pairing_undoes_it() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        r.phones.add(M, phone("p2"), &[8; 32]).unwrap();
        let suspended = |id: &str| {
            let v = r.phones.view();
            v.phones.iter().find(|p| p.id == id).unwrap().suspended
        };
        let l = lab(200, r#"{"suspended":["p1","stranger"]}"#);
        r.phones.sync(&l);
        assert!(suspended("p1") && !suspended("p2"));
        assert_eq!(l.2.lock().unwrap()[0], json!({ "phoneIds": ["p1", "p2"] }));

        // The Lab takes it back, or tries to say more: nothing changes.
        let l = lab(200, r#"{"suspended":[],"active":["p1"]}"#);
        r.phones.sync(&l);
        assert!(suspended("p1"));
        assert_eq!(l.2.lock().unwrap()[0], json!({ "phoneIds": ["p2"] }));

        r.phones.add(M, phone("p1"), &[9; 32]).unwrap();
        assert!(!suspended("p1"));
        assert_eq!(r.phones.view().phones.len(), 2);
        assert_eq!(r.keys.load("p1").unwrap(), Some([9; 32]));
    }

    #[test]
    fn a_lab_that_fails_or_talks_nonsense_suspends_nobody() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        for l in [
            lab(500, r#"{"suspended":["p1"]}"#),
            lab(404, "Unknown"),
            lab(200, "not json"),
            lab(200, r#"{"suspended":"p1"}"#),
            lab(200, r#"{"suspended":[1,null]}"#),
        ] {
            r.phones.sync(&l);
            assert!(!r.phones.view().phones[0].suspended);
        }
        // With no phones the Lab is not asked at all.
        r.phones.remove_all().unwrap();
        let l = lab(200, r#"{"suspended":[]}"#);
        r.phones.sync(&l);
        assert!(l.2.lock().unwrap().is_empty());
    }

    #[test]
    fn a_file_that_fails_any_check_gives_no_phones() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        let path = r.dir.path().join(FILE);
        let good: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let set = |key: &str, to: Value| {
            let mut v = good.clone();
            v["phones"][0][key] = to;
            v
        };
        let mut version = good.clone();
        version["version"] = json!(2);
        let mut twice = good.clone();
        twice["phones"]
            .as_array_mut()
            .unwrap()
            .push(good["phones"][0].clone());
        for (what, v) in [
            ("version", version),
            ("the same phone twice", twice),
            ("unknown field", set("x", json!(1))),
            ("bad id", set("id", json!("../p1"))),
            ("bad name", set("name", json!("a\u{202E}b"))),
            ("bad key", set("approvalKey", json!("AAAA"))),
            (
                "one key for both jobs",
                set("approvalKey", good["phones"][0]["labKey"].clone()),
            ),
        ] {
            fs::write(&path, v.to_string()).unwrap();
            let view = r.phones.view();
            assert!(view.damaged && view.phones.is_empty(), "{what}");
        }
        fs::write(&path, "{").unwrap();
        assert!(r.phones.view().damaged);
        fs::write(&path, good.to_string()).unwrap();
        assert_eq!(r.phones.view().phones.len(), 1);
    }

    #[test]
    fn a_new_enrollment_does_not_inherit_phones() {
        let r = rig();
        r.phones.add(M, phone("p1"), &[7; 32]).unwrap();
        *r.machine.lock().unwrap() = "machine_2".into();
        let view = r.phones.view();
        assert!(view.phones.is_empty() && !view.damaged);
        // A pairing that began under the old id cannot finish under the new.
        assert!(r.phones.add(M, phone("p2"), &[8; 32]).is_err());
        *r.machine.lock().unwrap() = String::new();
        assert!(r.phones.view().phones.is_empty());
        assert!(r.phones.add("", phone("p2"), &[8; 32]).is_err());
    }

    #[test]
    fn there_is_a_limit_and_a_failed_key_leaves_no_pin() {
        struct NoKeys;
        impl SealKeys for NoKeys {
            fn load(&self, _: &str) -> Result<Option<[u8; 32]>, String> {
                Ok(None)
            }
            fn save(&self, _: &str, _: &[u8; 32]) -> Result<(), String> {
                Err("locked".into())
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                Ok(())
            }
        }
        let r = rig();
        for i in 0..MAX_PHONES {
            let p = phone(&format!("p{i}"));
            r.phones.add(M, p, &[1; 32]).unwrap();
        }
        assert!(r.phones.add(M, phone("more"), &[1; 32]).is_err());
        // The same phone again is not one more.
        r.phones.add(M, phone("p3"), &[2; 32]).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let p = Phones::new(
            dir.path().to_owned(),
            Arc::new(NoKeys),
            Box::new(|| M.into()),
            None,
        );
        assert!(p.add(M, phone("p1"), &[1; 32]).is_err());
        assert!(p.view().phones.is_empty());
    }
}
