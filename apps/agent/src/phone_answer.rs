//! A paired phone's answer to one waiting request (docs/phone-approvals.md,
//! section 5).
//!
//! The Agent seals a copy of the request for each paired phone, the Lab
//! carries it, and the phone signs its answer. The Lab decides nothing here.
//! The Agent builds the signed bytes again from its own copy of the request;
//! the answer gives only the phone id, the proposal id, the choice and the
//! signature. The pin is read when the answer comes, so a phone that is
//! removed or suspended while a request waits cannot answer it.
//!
//! A good answer goes into the same slot as the answer from the approval bar,
//! and the first one in that slot wins.

use std::collections::HashSet;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;
use serde_json::{json, Value};

use crate::activity_log::{ActivityLog, CommandId, Event};
use crate::lane::Lane;
use crate::pairing::LabLine;
use crate::phone_crypto::{fields, random_bytes};
use crate::phones::{call_lab, Phones};
use crate::timed::asks_for_admin;

const ANSWER_TAG: &[u8] = b"626labs-phone-approval-v1";
const SEAL_TAG: &[u8] = b"626labs-phone-sealed-v1";
const POLL_EVERY: Duration = Duration::from_secs(3);
/// After this many bad answers for one request, only the bar can answer it.
const MAX_BAD: usize = 5;
/// Tries to send one phone its copy.
const MAX_PUTS: usize = 3;
/// The Lab's own limit on a sealed copy, in characters.
const MAX_SEALED_CHARS: usize = 24_000;

/// The request as the bar shows it. The strings are the ones that run.
#[derive(Debug, Clone)]
pub struct Request {
    pub command_id: String,
    pub sender_kind: String,
    pub sender_name: String,
    pub folder: String,
    pub command: String,
    /// 64 hex characters, or empty for a command.
    pub recipe_hash: String,
    /// Shown on the phone, not signed: the command is what runs.
    pub recipe_title: String,
    pub sends_output: bool,
    /// The recipe has the admin flag.
    pub admin: bool,
    pub expires_at_ms: u64,
}

impl Request {
    /// Admin rights stay at the keyboard (section 1).
    fn keyboard_only(&self) -> bool {
        self.admin || asks_for_admin(&self.command)
    }

    /// The bytes a phone signs (section 5.2).
    fn signed_bytes(&self, machine: &str, phone: &str, proposal: &[u8], choice: &str) -> Vec<u8> {
        fields(&[
            ANSWER_TAG,
            machine.as_bytes(),
            phone.as_bytes(),
            self.command_id.as_bytes(),
            proposal,
            self.sender_kind.as_bytes(),
            self.sender_name.as_bytes(),
            self.folder.as_bytes(),
            self.command.as_bytes(),
            self.recipe_hash.as_bytes(),
            if self.sends_output { b"1" } else { b"0" },
            &self.expires_at_ms.to_le_bytes(),
            choice.as_bytes(),
        ])
    }

    /// What the phone shows and signs, before sealing (section 5.1).
    fn plain(&self, machine: &str, machine_name: &str, proposal: &[u8]) -> Vec<u8> {
        json!({
            "v": 1,
            "machineId": machine,
            "machineName": machine_name,
            "commandId": self.command_id,
            "proposalId": B64.encode(proposal),
            "senderKind": self.sender_kind,
            "senderName": self.sender_name,
            "folder": self.folder,
            "command": self.command,
            "recipeHash": self.recipe_hash,
            "recipeTitle": self.recipe_title,
            "sendsOutput": self.sends_output,
            "expiresAtMs": self.expires_at_ms,
        })
        .to_string()
        .into_bytes()
    }
}

/// base64 of the nonce, then the sealed text with its tag. The associated data
/// ties the copy to one machine, one phone and one command.
fn seal(
    key: &[u8; 32],
    nonce: [u8; 12],
    machine: &str,
    phone: &str,
    command_id: &str,
    plain: &[u8],
) -> Option<String> {
    let aad = fields(&[
        SEAL_TAG,
        machine.as_bytes(),
        phone.as_bytes(),
        command_id.as_bytes(),
    ]);
    let sealed = Aes256Gcm::new_from_slice(key)
        .ok()?
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: &aad,
            },
        )
        .ok()?;
    Some(B64.encode([&nonce[..], &sealed].concat()))
}

fn signature_ok(approval_key: &str, bytes: &[u8], signature: &str) -> bool {
    let check = || {
        let der = B64.decode(approval_key).ok()?;
        let key = VerifyingKey::from_public_key_der(&der).ok()?;
        let signature = Signature::from_der(&B64.decode(signature).ok()?).ok()?;
        key.verify(bytes, &signature).ok()
    };
    check().is_some()
}

/// Takes a checked answer: true is once, false is deny. Returns whether it
/// came first.
pub type Accept = Box<dyn Fn(bool) -> bool + Send>;

/// Phones may answer while this lives. A drop ends that and tells the Lab.
pub struct Waiting {
    _stop: mpsc::Sender<()>,
}

pub struct PhoneAnswers {
    lane: Lane,
    phones: Arc<Phones>,
    lab: LabLine,
    machine_name: Box<dyn Fn() -> String + Send + Sync>,
    log: Option<Arc<ActivityLog>>,
    poll_every: Duration,
}

/// One request while it waits.
struct Open {
    request: Request,
    machine_id: String,
    proposal: [u8; 32],
    deadline: Instant,
}

impl PhoneAnswers {
    pub fn new(
        lane: Lane,
        phones: Arc<Phones>,
        lab: LabLine,
        machine_name: Box<dyn Fn() -> String + Send + Sync>,
        log: Option<Arc<ActivityLog>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            lane,
            phones,
            lab,
            machine_name,
            log,
            poll_every: POLL_EVERY,
        })
    }

    #[cfg(test)]
    pub fn polling_every(mut self: Arc<Self>, every: Duration) -> Arc<Self> {
        Arc::get_mut(&mut self).unwrap().poll_every = every;
        self
    }

    /// Offers the request to every paired phone, on its own thread. `None`
    /// when no phone may answer it: the bar is then the only way.
    pub fn offer(
        self: &Arc<Self>,
        request: Request,
        deadline: Instant,
        accept: Accept,
    ) -> Option<Waiting> {
        if !self.lane.may_call_lab() || request.keyboard_only() {
            return None;
        }
        let machine_id = self.phones.machine_id();
        let targets = self.phones.seal_keys();
        if machine_id.is_empty() || targets.is_empty() {
            return None;
        }
        let lab = (self.lab)()?;
        // New for every request and never the Lab's command id, so an old
        // answer cannot fit a new request.
        let proposal: [u8; 32] = random_bytes().ok()?;
        let plain = request.plain(&machine_id, &(self.machine_name)(), &proposal);
        let mut copies = Vec::new();
        for (phone, key) in &targets {
            let sealed = seal(
                key,
                random_bytes().ok()?,
                &machine_id,
                phone,
                &request.command_id,
                &plain,
            )?;
            if sealed.len() <= MAX_SEALED_CHARS {
                copies.push((phone.clone(), sealed));
            }
        }
        let open = Open {
            request,
            machine_id,
            proposal,
            deadline,
        };
        let (stop, stopped) = mpsc::channel();
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            me.run(lab.as_ref(), &open, copies, &stopped, &accept);
            let end = json!({ "commandId": open.request.command_id });
            let _ = call_lab(lab.as_ref(), "phone_request_end", &end);
        });
        Some(Waiting { _stop: stop })
    }

    fn run(
        &self,
        lab: &dyn crate::machine_call::MachineTransport,
        open: &Open,
        mut copies: Vec<(String, String)>,
        stopped: &mpsc::Receiver<()>,
        accept: &Accept,
    ) {
        if !self.lane.may_call_lab() {
            return;
        }
        let id = &open.request.command_id;
        let mut stored = false;
        let mut puts = 0;
        // The Lab repeats an answer on each poll. One answer counts once.
        let mut seen: HashSet<String> = HashSet::new();
        loop {
            let left = open.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            // A retry sends the same copy: a new one would clear an answer.
            copies.retain(|(phone, sealed)| {
                let body = json!({
                    "commandId": id,
                    "phoneId": phone,
                    "sealed": sealed,
                    "expiresInMs": left.as_millis() as u64,
                });
                let Ok(got) = call_lab(lab, "phone_request_put", &body) else {
                    return true;
                };
                stored |= got.get("stored") == Some(&Value::Bool(true));
                if got.get("suspended") == Some(&Value::Bool(true)) {
                    self.phones.suspend_one(phone);
                }
                false
            });
            puts += 1;
            if puts >= MAX_PUTS {
                copies.clear();
            }
            if !stored && copies.is_empty() {
                return;
            }
            match stopped.recv_timeout(self.poll_every.min(left)) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return,
            }
            if !stored {
                continue;
            }
            let Ok(got) = call_lab(lab, "phone_answers", &json!({ "commandId": id })) else {
                continue;
            };
            for answer in got
                .get("answers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if !seen.insert(answer.to_string()) {
                    continue;
                }
                if let Some(once) = self.check(open, answer) {
                    // False when the bar was first. Either way it is over.
                    accept(once);
                    return;
                }
                if let Some(log) = &self.log {
                    log.record(&Event::PhoneAnswerRefused(CommandId::new(id)));
                }
                // Every answer so far was bad, or this loop had ended.
                if seen.len() >= MAX_BAD {
                    return;
                }
            }
        }
    }

    /// The checks of section 5.3. `Some(true)` is once, `Some(false)` is deny.
    fn check(&self, open: &Open, answer: &Value) -> Option<bool> {
        let text = |key: &str| answer.get(key).and_then(Value::as_str);
        let (phone, choice) = (text("phoneId")?, text("choice")?);
        if B64.decode(text("proposalId")?).ok()? != open.proposal {
            return None;
        }
        let once = match choice {
            "once" => true,
            "deny" => false,
            _ => return None,
        };
        if open.request.keyboard_only() || Instant::now() >= open.deadline {
            return None;
        }
        let key = self.phones.approval_key(&open.machine_id, phone)?;
        let bytes = open
            .request
            .signed_bytes(&open.machine_id, phone, &open.proposal, choice);
        signature_ok(&key, &bytes, text("signature")?).then_some(once)
    }
}

#[cfg(test)]
pub mod fake {
    //! A Lab and a phone for tests, here and in `propose.rs`.
    use super::*;
    use crate::machine_call::MachineTransport;
    use crate::phones::{MemorySealKeys, Phone};
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;
    use p256::pkcs8::EncodePublicKey;
    use std::path::Path;
    use std::sync::Mutex;

    pub const M: &str = "m_1";

    pub fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_slice(&[seed; 32]).unwrap()
    }

    fn public(key: &SigningKey) -> String {
        let der = key.verifying_key().to_public_key_der().unwrap();
        B64.encode(der.as_bytes())
    }

    /// Phones p1 (approval key 1) and p2 (approval key 2), both with Lab key 9.
    pub fn phones(home: &Path) -> Arc<Phones> {
        let phones = Phones::new(
            home.to_owned(),
            Arc::new(MemorySealKeys::default()),
            Box::new(|| M.into()),
            None,
        );
        for n in [1u8, 2] {
            let phone = Phone {
                id: format!("p{n}"),
                name: "Fold".into(),
                approval_key: public(&signing_key(n)),
                lab_key: public(&signing_key(9)),
                paired_at_ms: 1,
                suspended: false,
            };
            phones.add(M, phone, &[n; 32]).unwrap();
        }
        phones
    }

    /// The copy a phone opened, as JSON.
    pub fn open_copy(put: &Value) -> Value {
        let phone = put["phoneId"].as_str().unwrap();
        let key = [phone.as_bytes()[1] - b'0'; 32];
        let sealed = B64.decode(put["sealed"].as_str().unwrap()).unwrap();
        let aad = fields(&[
            SEAL_TAG,
            M.as_bytes(),
            phone.as_bytes(),
            put["commandId"].as_str().unwrap().as_bytes(),
        ]);
        let plain = Aes256Gcm::new_from_slice(&key)
            .unwrap()
            .decrypt(
                Nonce::from_slice(&sealed[..12]),
                Payload {
                    msg: &sealed[12..],
                    aad: &aad,
                },
            )
            .unwrap();
        serde_json::from_slice(&plain).unwrap()
    }

    /// The request as the phone knows it, from its copy.
    fn from_copy(c: &Value) -> Request {
        let s = |k: &str| c[k].as_str().unwrap().to_owned();
        Request {
            command_id: s("commandId"),
            sender_kind: s("senderKind"),
            sender_name: s("senderName"),
            folder: s("folder"),
            command: s("command"),
            recipe_hash: s("recipeHash"),
            recipe_title: s("recipeTitle"),
            sends_output: c["sendsOutput"].as_bool().unwrap(),
            admin: false,
            expires_at_ms: c["expiresAtMs"].as_u64().unwrap(),
        }
    }

    /// An answer signed with `key`, over a copy the test may have changed.
    pub fn answer(copy: &Value, phone: &str, choice: &str, key: &SigningKey) -> Value {
        let proposal = copy["proposalId"].as_str().unwrap();
        let bytes = from_copy(copy).signed_bytes(
            copy["machineId"].as_str().unwrap(),
            phone,
            &B64.decode(proposal).unwrap(),
            choice,
        );
        let signature: Signature = key.sign(&bytes);
        json!({
            "phoneId": phone, "proposalId": proposal, "choice": choice,
            "signature": B64.encode(signature.to_der().as_bytes()),
        })
    }

    type OnPut = Box<dyn Fn(&Value) -> Vec<Value> + Send + Sync>;

    /// Stores copies and gives back whatever the script answers to each put.
    pub struct Lab {
        pub calls: Mutex<Vec<(String, Value)>>,
        answers: Mutex<Vec<Value>>,
        on_put: OnPut,
        /// Puts to fail before one works.
        pub fail_puts: Mutex<usize>,
        pub suspended: bool,
    }

    impl Lab {
        pub fn new(on_put: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static) -> Self {
            Self {
                calls: Mutex::default(),
                answers: Mutex::default(),
                on_put: Box::new(on_put),
                fail_puts: Mutex::new(0),
                suspended: false,
            }
        }
        pub fn bodies(&self, tool: &str) -> Vec<Value> {
            let all = self.calls.lock().unwrap();
            all.iter()
                .filter(|(t, _)| t == tool)
                .map(|(_, b)| b.clone())
                .collect()
        }
        pub fn wait_for(&self, tool: &str, count: usize) -> Vec<Value> {
            for _ in 0..2000 {
                let got = self.bodies(tool);
                if got.len() >= count {
                    return got;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("the Lab did not get {count} {tool}");
        }
        pub fn wait_for_end(&self) {
            self.wait_for("phone_request_end", 1);
        }
    }

    impl MachineTransport for Lab {
        fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
            let call = (tool.to_owned(), body.clone());
            self.calls.lock().unwrap().push(call);
            let result = match tool {
                "phone_request_put" => {
                    let mut fail = self.fail_puts.lock().unwrap();
                    if *fail > 0 {
                        *fail -= 1;
                        return Err("no network".into());
                    }
                    let new = (self.on_put)(body);
                    self.answers.lock().unwrap().extend(new);
                    json!({ "stored": !self.suspended, "suspended": self.suspended })
                }
                "phone_answers" => json!({ "answers": *self.answers.lock().unwrap() }),
                _ => json!({}),
            };
            Ok((200, json!({ "result": result.to_string() })))
        }
    }

    pub fn answers(phones: Arc<Phones>, lab: &Arc<Lab>) -> Arc<PhoneAnswers> {
        let line = Arc::clone(lab);
        PhoneAnswers::new(
            crate::lane::Lane::Lab,
            phones,
            Box::new(move || Some(line.clone() as Arc<dyn MachineTransport>)),
            Box::new(|| "Desk".into()),
            None,
        )
        .polling_every(Duration::from_millis(5))
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{answer, answers, open_copy, phones, signing_key, Lab};
    use super::*;
    use std::sync::Mutex;

    fn request() -> Request {
        Request {
            command_id: "c1".into(),
            sender_kind: "oauth".into(),
            sender_name: "Claude".into(),
            folder: r"C:\Users\someone\Projects\app".into(),
            command: "git status".into(),
            recipe_hash: String::new(),
            recipe_title: String::new(),
            sends_output: false,
            admin: false,
            expires_at_ms: 1_800_000_000_000,
        }
    }

    /// Offers `request` for `ms` and returns what was accepted.
    /// Long enough that no test waits for it to pass.
    const LONG_MS: u64 = 10_000;

    fn offer(a: &Arc<PhoneAnswers>, request: Request, ms: u64) -> (bool, Vec<bool>) {
        offer_while(a, request, ms, || true)
    }

    /// Offers the request until the Agent has read and judged the answers: at
    /// the third poll, all that came with the second is done. A fixed time
    /// could end before that, and then a refusal would prove nothing.
    fn offer_until_judged(a: &Arc<PhoneAnswers>, lab: &Lab) -> Vec<bool> {
        let got = offer_while(a, request(), 10_000, || {
            lab.bodies("phone_answers").len() < 3
        });
        assert!(got.0);
        assert!(!got.1.is_empty() || lab.bodies("phone_answers").len() >= 3);
        got.1
    }

    /// Offers the request until the Lab has `count` calls of `tool`. A short
    /// fixed time is a race: on a busy machine the thread can start after it,
    /// and then nothing was sent at all.
    fn offer_until(a: &Arc<PhoneAnswers>, lab: &Lab, tool: &str, count: usize) -> Vec<bool> {
        let got = offer_while(a, request(), LONG_MS, || lab.bodies(tool).len() < count);
        assert!(got.0);
        assert!(
            lab.bodies(tool).len() >= count,
            "the Lab did not get {count} {tool}"
        );
        got.1
    }

    fn offer_while(
        a: &Arc<PhoneAnswers>,
        request: Request,
        ms: u64,
        go_on: impl Fn() -> bool,
    ) -> (bool, Vec<bool>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&got);
        let deadline = Instant::now() + Duration::from_millis(ms);
        let accept: Accept = Box::new(move |once| {
            sink.lock().unwrap().push(once);
            true
        });
        let waiting = a.offer(request, deadline, accept);
        let offered = waiting.is_some();
        while offered && go_on() && Instant::now() < deadline && got.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(waiting);
        let got = got.lock().unwrap().clone();
        (offered, got)
    }

    fn rig(
        on_put: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static,
    ) -> (tempfile::TempDir, Arc<Phones>, Arc<Lab>, Arc<PhoneAnswers>) {
        let dir = tempfile::tempdir().unwrap();
        let p = phones(dir.path());
        let lab = Arc::new(Lab::new(on_put));
        let a = answers(p.clone(), &lab);
        (dir, p, lab, a)
    }

    #[test]
    fn the_bytes_match_the_node_vectors() {
        let all: Value =
            serde_json::from_str(include_str!("../tests/phone-answer-vectors.json")).unwrap();
        let list = all["answers"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        for v in list {
            let s = |k: &str| v[k].as_str().unwrap();
            let request = Request {
                command_id: s("commandId").into(),
                sender_kind: s("senderKind").into(),
                sender_name: s("senderName").into(),
                folder: s("folder").into(),
                command: s("command").into(),
                recipe_hash: s("recipeHash").into(),
                recipe_title: String::new(),
                sends_output: v["sendsOutput"].as_bool().unwrap(),
                admin: false,
                expires_at_ms: v["expiresAtMs"].as_u64().unwrap(),
            };
            let proposal = B64.decode(s("proposalId")).unwrap();
            let bytes = request.signed_bytes(s("machineId"), s("phoneId"), &proposal, s("choice"));
            assert_eq!(B64.encode(&bytes), s("signedBytes"));
            assert!(signature_ok(s("approvalKey"), &bytes, s("signature")));
            let mut other = bytes.clone();
            *other.last_mut().unwrap() ^= 1;
            assert!(!signature_ok(s("approvalKey"), &other, s("signature")));

            let key = B64.decode(s("sealKey")).unwrap().try_into().unwrap();
            let nonce = B64.decode(s("nonce")).unwrap().try_into().unwrap();
            let sealed = seal(
                &key,
                nonce,
                s("machineId"),
                s("phoneId"),
                s("commandId"),
                s("plain").as_bytes(),
            );
            assert_eq!(sealed.unwrap(), s("sealed"));
        }
    }

    #[test]
    fn each_phone_gets_its_own_copy_with_the_whole_request() {
        let (_d, _p, lab, a) = rig(|_| vec![]);
        offer_until(&a, &lab, "phone_request_put", 2);
        lab.wait_for_end();
        let puts = lab.bodies("phone_request_put");
        assert_eq!(puts.len(), 2, "{puts:?}");
        for put in &puts {
            let c = open_copy(put);
            assert_eq!(c["command"], "git status");
            assert_eq!(c["folder"], r"C:\Users\someone\Projects\app");
            assert_eq!(c["machineName"], "Desk");
            assert_ne!(c["proposalId"], c["commandId"]);
            // The Lab sees none of it.
            let outside = put.to_string();
            assert!(!outside.contains("git status") && !outside.contains("Projects"));
            assert!(put["expiresInMs"].as_u64().unwrap() <= LONG_MS);
        }
        assert_ne!(puts[0]["sealed"], puts[1]["sealed"]);
        // A second request never reuses a proposal id.
        offer_until(&a, &lab, "phone_request_put", 4);
        let puts = lab.bodies("phone_request_put");
        assert_eq!(puts.len(), 4, "{puts:?}");
        assert_ne!(
            open_copy(&puts[0])["proposalId"],
            open_copy(&puts[2])["proposalId"]
        );
    }

    #[test]
    fn a_good_answer_is_taken_once_and_ends_the_request() {
        for (choice, want) in [("once", true), ("deny", false)] {
            let (_d, _p, lab, a) = rig(move |put| {
                let phone = put["phoneId"].as_str().unwrap();
                let key = signing_key(phone.as_bytes()[1] - b'0');
                vec![answer(&open_copy(put), phone, choice, &key)]
            });
            // Both phones answered. Only one answer counts.
            assert_eq!(offer(&a, request(), 2000), (true, vec![want]));
            lab.wait_for_end();
        }
    }

    #[test]
    fn a_bad_answer_is_refused_whatever_is_wrong_with_it() {
        type Change = fn(&Value) -> Value;
        fn changed(put: &Value, field: &str, to: Value) -> Value {
            let mut c = open_copy(put);
            c[field] = to;
            answer(&c, "p1", "once", &signing_key(1))
        }
        fn edited(put: &Value, field: &str, to: &str) -> Value {
            let mut a = answer(&open_copy(put), "p1", "once", &signing_key(1));
            a[field] = json!(to);
            a
        }
        let cases: Vec<(&str, Change)> = vec![
            ("another phone's key", |p| {
                answer(&open_copy(p), "p1", "once", &signing_key(2))
            }),
            ("the phone's Lab key", |p| {
                answer(&open_copy(p), "p1", "once", &signing_key(9))
            }),
            ("a phone nobody paired", |p| {
                answer(&open_copy(p), "p7", "once", &signing_key(1))
            }),
            ("signed deny, sent once", |p| {
                let mut a = answer(&open_copy(p), "p1", "deny", &signing_key(1));
                a["choice"] = json!("once");
                a
            }),
            ("a timed choice", |p| {
                answer(&open_copy(p), "p1", "30d", &signing_key(1))
            }),
            ("another command", |p| {
                changed(p, "command", json!("git push"))
            }),
            ("another folder", |p| changed(p, "folder", json!(r"C:\x"))),
            ("another sender", |p| {
                changed(p, "senderName", json!("Someone"))
            }),
            ("another sender kind", |p| {
                changed(p, "senderKind", json!("agent"))
            }),
            ("another machine", |p| changed(p, "machineId", json!("m_2"))),
            ("another command id", |p| {
                changed(p, "commandId", json!("c0"))
            }),
            ("another recipe", |p| changed(p, "recipeHash", json!("ab"))),
            ("another word on the output", |p| {
                changed(p, "sendsOutput", json!(true))
            }),
            ("another expiry", |p| changed(p, "expiresAtMs", json!(1))),
            ("an old proposal id", |p| {
                changed(p, "proposalId", json!(B64.encode([5u8; 32])))
            }),
            ("a swapped proposal id", |p| {
                edited(p, "proposalId", &B64.encode([5u8; 32]))
            }),
            ("a signature that is not one", |p| {
                edited(p, "signature", "AAAA")
            }),
            ("no signature", |_| json!({ "phoneId": "p1" })),
            ("not an object", |_| json!("once")),
        ];
        for (what, change) in cases {
            let (_d, _p, lab, a) = rig(move |put| {
                if put["phoneId"] == "p1" {
                    vec![change(put)]
                } else {
                    vec![]
                }
            });
            assert!(offer_until_judged(&a, &lab).is_empty(), "{what}");
        }
    }

    #[test]
    fn five_bad_answers_close_the_phone_way_and_one_bad_one_does_not() {
        for (bad, want) in [(1, vec![true]), (4, vec![true]), (5, vec![])] {
            let (_d, _p, lab, a) = rig(move |put| {
                if put["phoneId"] != "p1" {
                    return vec![];
                }
                let copy = open_copy(put);
                let mut all: Vec<Value> = (0..bad)
                    .map(|n| json!({ "phoneId": "p1", "n": n }))
                    .collect();
                all.push(answer(&copy, "p1", "once", &signing_key(1)));
                all
            });
            let ms = if want.is_empty() { 150 } else { 3000 };
            assert_eq!(offer(&a, request(), ms).1, want, "{bad} bad");
            lab.wait_for_end();
        }
        // The same bad answer on every poll counts once.
        let (_d, _p, lab, a) = rig(|_| vec![json!("bad")]);
        offer(&a, request(), 1000);
        assert!(lab.bodies("phone_answers").len() > 6);
    }

    #[test]
    fn a_phone_removed_or_suspended_meanwhile_cannot_answer() {
        for suspend in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let p = phones(dir.path());
            let p2 = Arc::clone(&p);
            let lab = Arc::new(Lab::new(move |put| {
                if put["phoneId"] != "p1" {
                    return vec![];
                }
                let a = answer(&open_copy(put), "p1", "once", &signing_key(1));
                if suspend {
                    p2.suspend_one("p1");
                } else {
                    p2.remove("p1").unwrap();
                }
                vec![a]
            }));
            let a = answers(p, &lab);
            assert!(offer_until_judged(&a, &lab).is_empty());
        }
    }

    #[test]
    fn admin_requests_and_machines_with_no_phone_stay_at_the_keyboard() {
        let (_d, p, lab, a) = rig(|_| vec![]);
        let mut flagged = request();
        flagged.admin = true;
        let mut asks = request();
        asks.command = "sudo reboot".into();
        assert!(!offer(&a, flagged, 20).0);
        assert!(!offer(&a, asks, 20).0);
        p.suspend_one("p1");
        p.remove("p2").unwrap();
        assert!(!offer(&a, request(), 20).0);
        assert!(lab.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn a_failed_put_is_sent_again_with_the_same_copy() {
        let (_d, p, lab, a) = rig(|put| {
            vec![answer(
                &open_copy(put),
                put["phoneId"].as_str().unwrap(),
                "once",
                &signing_key(1),
            )]
        });
        p.remove("p2").unwrap();
        *lab.fail_puts.lock().unwrap() = 2;
        assert_eq!(offer(&a, request(), 2000).1, [true]);
        let puts = lab.bodies("phone_request_put");
        assert_eq!(puts.len(), 3);
        assert!(puts.iter().all(|x| x["sealed"] == puts[0]["sealed"]));
        // After three tries it gives up, and the bar goes on alone.
        *lab.fail_puts.lock().unwrap() = 99;
        // It ends by itself: the wait is for its end call, not for a time.
        assert!(offer_until(&a, &lab, "phone_request_end", 2).is_empty());
        assert_eq!(lab.bodies("phone_request_put").len(), 6);
    }

    #[test]
    fn a_phone_the_lab_calls_suspended_is_suspended_here() {
        let dir = tempfile::tempdir().unwrap();
        let p = phones(dir.path());
        let mut lab = Lab::new(|_| vec![]);
        lab.suspended = true;
        let lab = Arc::new(lab);
        let a = answers(p.clone(), &lab);
        offer_until(&a, &lab, "phone_request_put", 2);
        lab.wait_for_end();
        assert!(p.view().phones.iter().all(|x| x.suspended));
        assert!(lab.bodies("phone_answers").is_empty());
    }
}
