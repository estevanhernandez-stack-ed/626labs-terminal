//! Pairing one phone from the Phones view (docs/phone-approvals.md, section 4).
//!
//! Add a phone opens a pairing at the Lab and shows a QR code for 2 minutes.
//! The first message with a good MAC wins; the Agent then sends `r`, and both
//! screens show 6 digits. The phone is saved only when the person presses the
//! button that says that the digits match. Every other end saves nothing.
//!
//! The window starts and ends this. Nothing the Lab sends can start it or
//! confirm it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use qrcodegen::{QrCode, QrCodeEcc};
use serde::Serialize;
use serde_json::{json, Value};

use crate::enrollment::now_ms;
use crate::lane::{Lane, LOCAL_ONLY};
use crate::machine_call::MachineTransport;
use crate::phone_crypto::{Offer, PairSecrets};
use crate::phones::{call_lab, Phone, Phones};

/// The QR code's life, as at the Lab.
const QR_LIFE: Duration = Duration::from_secs(120);
/// How long the digits wait for the person.
const COMPARE_LIFE: Duration = Duration::from_secs(120);
const POLL_EVERY: Duration = Duration::from_secs(2);

const NOT_ENROLLED: &str = "This machine is not enrolled.";
const NO_LAB: &str = "The Lab could not be reached. Try again.";
const LAB_TOO_OLD: &str = "The Lab does not know phones yet.";
const REVOKED: &str = "The Lab refused this machine. Check its enrollment in Status.";
const NOT_SENT: &str = "The phone could not be told to go on. Try again.";

/// What the Phones view shows. Plain text, set with textContent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PairView {
    Idle,
    Opening,
    /// `rows` is the QR code: for each row, a text of 0 (light) and 1 (dark).
    Scan {
        rows: Vec<String>,
        expires_at_ms: u64,
    },
    /// `token` names this pairing: a press for an older one does nothing.
    Compare {
        token: u64,
        name: String,
        digits: String,
        expires_at_ms: u64,
    },
    Paired {
        name: String,
    },
    Expired,
    Failed {
        reason: String,
    },
}

/// A phone with a good MAC, waiting for the person's word.
struct Waiting {
    machine_id: String,
    secrets: PairSecrets,
    offer: Offer,
    until: Instant,
}

struct Inner {
    /// Goes up with every start, cancel and time-out. A thread from an older
    /// pairing sees that and stops.
    token: u64,
    view: PairView,
    waiting: Option<Waiting>,
}

/// The signed line to the Lab, or `None` when this machine is not enrolled.
pub type LabLine = Box<dyn Fn() -> Option<Arc<dyn MachineTransport>> + Send + Sync>;

pub struct PairFlow {
    lane: Lane,
    phones: Arc<Phones>,
    lab: LabLine,
    secrets: fn() -> Result<PairSecrets, String>,
    inner: Mutex<Inner>,
    qr_life: Duration,
    compare_life: Duration,
    poll_every: Duration,
}

/// The QR code as rows of 0 and 1.
fn qr_rows(text: &str) -> Option<Vec<String>> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let side = code.size();
    let row = |y| {
        (0..side)
            .map(|x| if code.get_module(x, y) { '1' } else { '0' })
            .collect()
    };
    Some((0..side).map(row).collect())
}

fn failed(why: &str) -> PairView {
    PairView::Failed {
        reason: why.to_owned(),
    }
}

impl PairFlow {
    pub fn new(lane: Lane, phones: Arc<Phones>, lab: LabLine) -> Arc<Self> {
        Arc::new(Self {
            lane,
            phones,
            lab,
            secrets: PairSecrets::generate,
            inner: Mutex::new(Inner {
                token: 0,
                view: PairView::Idle,
                waiting: None,
            }),
            qr_life: QR_LIFE,
            compare_life: COMPARE_LIFE,
            poll_every: POLL_EVERY,
        })
    }

    pub fn view(&self) -> PairView {
        let mut i = self.inner.lock().unwrap();
        if i.waiting
            .as_ref()
            .is_some_and(|w| Instant::now() >= w.until)
        {
            i.token += 1;
            i.waiting = None;
            i.view = PairView::Expired;
        }
        i.view.clone()
    }

    /// Changes the view, unless a newer pairing took over.
    fn set(&self, token: u64, view: PairView) -> bool {
        let mut i = self.inner.lock().unwrap();
        if i.token != token {
            return false;
        }
        i.view = view;
        true
    }

    fn current(&self, token: u64) -> bool {
        self.inner.lock().unwrap().token == token
    }

    /// Ends whatever runs and shows `view`. Returns the new token.
    fn restart(&self, view: PairView) -> u64 {
        let mut i = self.inner.lock().unwrap();
        i.token += 1;
        i.waiting = None;
        i.view = view;
        i.token
    }

    /// Starts a pairing. A running one ends: its QR code no longer works.
    pub fn start(self: &Arc<Self>) -> PairView {
        if !self.lane.may_call_lab() {
            return failed(LOCAL_ONLY);
        }
        let token = self.restart(PairView::Opening);
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            if let Err(view) = me.run(token) {
                me.set(token, view);
            }
        });
        PairView::Opening
    }

    /// Ends a pairing that is not confirmed. Nothing is saved.
    pub fn cancel(&self) -> PairView {
        self.restart(PairView::Idle);
        self.close();
        PairView::Idle
    }

    /// Tells the Lab to forget the pairing. Best effort, off this thread.
    fn close(&self) {
        if !self.lane.may_call_lab() {
            return;
        }
        if let Some(lab) = (self.lab)() {
            std::thread::spawn(move || {
                let _ = call_lab(lab.as_ref(), "phone_pair_close", &json!({}));
            });
        }
    }

    fn run(&self, token: u64) -> Result<(), PairView> {
        if !self.lane.may_call_lab() {
            return Err(failed(LOCAL_ONLY));
        }
        let machine_id = self.phones.machine_id();
        let lab = (self.lab)()
            .filter(|_| !machine_id.is_empty())
            .ok_or_else(|| failed(NOT_ENROLLED))?;
        let secrets = (self.secrets)().map_err(|e| failed(&e))?;
        let rows = qr_rows(&secrets.qr_text(&machine_id))
            .ok_or_else(|| failed("The QR code could not be made."))?;

        call_lab(lab.as_ref(), "phone_pair_open", &json!({})).map_err(|status| {
            failed(match status {
                404 => LAB_TOO_OLD,
                401 | 403 => REVOKED,
                _ => NO_LAB,
            })
        })?;
        let until = Instant::now() + self.qr_life;
        let scan = PairView::Scan {
            rows,
            expires_at_ms: now_ms() + self.qr_life.as_millis() as u64,
        };
        if !self.set(token, scan) {
            return Ok(());
        }

        let offer = loop {
            std::thread::sleep(self.poll_every);
            if !self.current(token) {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(PairView::Expired);
            }
            // A failed poll is tried again until the time is up.
            let Ok(answer) = call_lab(lab.as_ref(), "phone_pair_poll", &json!({})) else {
                continue;
            };
            let first_good = answer
                .get("offers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find_map(|o| {
                    let id = o.get("phoneId")?.as_str()?;
                    let message = o.get("message")?.as_str()?;
                    secrets.read_offer(&machine_id, id, message)
                });
            if let Some(offer) = first_good {
                break offer;
            }
        };

        // From here the phone is fixed. Only now may the Lab learn `r`.
        let body = json!({ "phoneId": offer.phone_id, "message": secrets.reveal() });
        let mut tries = 1;
        while let Err(status) = call_lab(lab.as_ref(), "phone_pair_reveal", &body) {
            if status == 409 || tries >= 3 {
                return Err(failed(NOT_SENT));
            }
            tries += 1;
            std::thread::sleep(self.poll_every);
        }

        let mut i = self.inner.lock().unwrap();
        if i.token == token {
            i.view = PairView::Compare {
                token,
                name: offer.name.clone(),
                digits: secrets.digits(&offer),
                expires_at_ms: now_ms() + self.compare_life.as_millis() as u64,
            };
            i.waiting = Some(Waiting {
                machine_id,
                secrets,
                offer,
                until: Instant::now() + self.compare_life,
            });
        }
        Ok(())
    }

    /// The person says that both screens show the same digits. Saves the
    /// phone. A press for an older pairing, or after the time ran out, does
    /// nothing.
    pub fn confirm(&self, token: u64) -> PairView {
        self.view(); // Ends the wait when its time ran out.
        let w = {
            let mut i = self.inner.lock().unwrap();
            if i.token != token {
                return i.view.clone();
            }
            match i.waiting.take() {
                Some(w) => w,
                None => return i.view.clone(),
            }
        };
        let Offer {
            phone_id: id,
            name,
            approval_key,
            lab_key,
            ..
        } = w.offer;
        let seal_key = w.secrets.seal_key(&w.machine_id, &id);
        let phone = Phone {
            id,
            name: name.clone(),
            approval_key,
            lab_key,
            paired_at_ms: now_ms(),
            suspended: false,
        };
        let view = match self.phones.add(&w.machine_id, phone, &seal_key) {
            Ok(()) => PairView::Paired { name },
            Err(why) => failed(&format!("The phone was not saved: {why}.")),
        };
        self.set(token, view.clone());
        self.close();
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone_crypto::vectors;
    use crate::phones::{MemorySealKeys, SealKeys};

    const M: &str = "machine_1";

    fn known() -> PairSecrets {
        PairSecrets::from_parts([1; 32], [2; 32])
    }

    /// The Lab's pairing relay, as far as the Agent sees it.
    #[derive(Default)]
    struct Lab {
        calls: Mutex<Vec<(String, Value)>>,
        offers: Mutex<Vec<(&'static str, String)>>,
        refuse: Mutex<Option<(&'static str, u16)>>,
    }

    impl Lab {
        fn calls(&self, name: &str) -> Vec<Value> {
            let all = self.calls.lock().unwrap();
            all.iter()
                .filter(|(n, _)| n == name)
                .map(|(_, b)| b.clone())
                .collect()
        }
        fn wait_for(&self, name: &str) -> Vec<Value> {
            for _ in 0..1000 {
                let got = self.calls(name);
                if !got.is_empty() {
                    return got;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the Lab never got {name}");
        }
    }

    impl MachineTransport for Lab {
        fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
            let call = (tool.to_owned(), body.clone());
            self.calls.lock().unwrap().push(call);
            match *self.refuse.lock().unwrap() {
                Some((name, 0)) if name == tool => return Err("no network".into()),
                Some((name, s)) if name == tool => {
                    return Ok((s, json!({ "result": "the Lab's own words" })));
                }
                _ => {}
            }
            let result = if tool == "phone_pair_poll" {
                let offers = self.offers.lock().unwrap();
                let list: Vec<Value> = offers
                    .iter()
                    .map(|(id, m)| json!({ "phoneId": id, "message": m }))
                    .collect();
                json!({ "open": true, "offers": list })
            } else {
                json!({})
            };
            Ok((200, json!({ "result": result.to_string() })))
        }
    }

    struct Rig {
        _dir: tempfile::TempDir,
        lab: Arc<Lab>,
        phones: Arc<Phones>,
        keys: Arc<MemorySealKeys>,
        flow: Arc<PairFlow>,
    }

    fn rig_with(qr_ms: u64, compare_ms: u64, machine: &'static str) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let keys = Arc::new(MemorySealKeys::default());
        let phones = Phones::new(
            dir.path().to_owned(),
            keys.clone(),
            Box::new(move || machine.into()),
            None,
        );
        let lab = Arc::new(Lab::default());
        let line = Arc::clone(&lab);
        let mut flow = PairFlow::new(
            Lane::Lab,
            phones.clone(),
            Box::new(move || Some(line.clone() as Arc<dyn MachineTransport>)),
        );
        let f = Arc::get_mut(&mut flow).unwrap();
        f.secrets = || Ok(known());
        f.qr_life = Duration::from_millis(qr_ms);
        f.compare_life = Duration::from_millis(compare_ms);
        f.poll_every = Duration::from_millis(5);
        Rig {
            _dir: dir,
            lab,
            phones,
            keys,
            flow,
        }
    }

    fn rig() -> Rig {
        rig_with(10_000, 10_000, M)
    }

    fn until(f: &PairFlow, done: impl Fn(&PairView) -> bool) -> PairView {
        for _ in 0..1000 {
            let v = f.view();
            if done(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("stuck at {:?}", f.view());
    }

    fn offer(id: &'static str, name: &str) -> (&'static str, String) {
        (id, vectors::offer(&known(), M, id, name))
    }

    fn compare(r: &Rig) -> (u64, String, String) {
        match until(&r.flow, |v| matches!(v, PairView::Compare { .. })) {
            PairView::Compare {
                token,
                name,
                digits,
                ..
            } => (token, name, digits),
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_phone_is_saved_only_after_the_person_confirms() {
        let r = rig();
        r.flow.start();
        let scan = until(&r.flow, |v| matches!(v, PairView::Scan { .. }));
        let PairView::Scan { rows, .. } = scan else {
            unreachable!()
        };
        assert_eq!(rows, qr_rows(&known().qr_text(M)).unwrap());
        assert!(rows.iter().all(|row| row.len() == rows.len()));
        // `r` stays here while no phone has shown its keys.
        std::thread::sleep(Duration::from_millis(40));
        assert!(r.lab.calls("phone_pair_reveal").is_empty());

        r.lab.offers.lock().unwrap().push(offer("p1", "Fold"));
        let (token, name, digits) = compare(&r);
        let seen = known().read_offer(M, "p1", &offer("p1", "Fold").1).unwrap();
        assert_eq!((name.as_str(), digits), ("Fold", known().digits(&seen)));
        assert_eq!(
            r.lab.calls("phone_pair_reveal"),
            [json!({ "phoneId": "p1", "message": known().reveal() })]
        );
        assert!(r.phones.view().phones.is_empty());

        let done = r.flow.confirm(token);
        assert_eq!(
            done,
            PairView::Paired {
                name: "Fold".into()
            }
        );
        assert_eq!(r.phones.view().phones[0].id, "p1");
        assert_eq!(r.keys.load("p1").unwrap(), Some(known().seal_key(M, "p1")));
        r.lab.wait_for("phone_pair_close");
        // A second press changes nothing.
        assert_eq!(r.flow.confirm(token), done);
        assert_eq!(r.phones.view().phones.len(), 1);
    }

    #[test]
    fn a_bad_offer_is_passed_over_and_the_first_good_one_wins() {
        let r = rig();
        let wrong = PairSecrets::from_parts([3; 32], [2; 32]);
        *r.lab.offers.lock().unwrap() = vec![
            ("p0", vectors::offer(&wrong, M, "p0", "Evil")),
            ("p1", vectors::offer(&known(), M, "someone", "Posing")),
            offer("p2", "Fold"),
            offer("p3", "Late"),
        ];
        r.flow.start();
        assert_eq!(compare(&r).1, "Fold");
        assert_eq!(r.lab.calls("phone_pair_reveal")[0]["phoneId"], "p2");
    }

    #[test]
    fn cancel_and_a_new_start_save_nothing_and_kill_the_old_button() {
        let r = rig();
        r.lab.offers.lock().unwrap().push(offer("p1", "Fold"));
        r.flow.start();
        let (old, _, _) = compare(&r);
        assert_eq!(r.flow.cancel(), PairView::Idle);
        assert_eq!(r.flow.confirm(old), PairView::Idle);

        r.flow.start();
        let (new, _, _) = compare(&r);
        assert_ne!(old, new);
        assert!(matches!(r.flow.confirm(old), PairView::Compare { .. }));
        assert!(r.phones.view().phones.is_empty());
        assert!(matches!(r.flow.confirm(new), PairView::Paired { .. }));
    }

    #[test]
    fn the_qr_code_and_the_digits_run_out() {
        let r = rig_with(60, 10_000, M);
        r.flow.start();
        until(&r.flow, |v| *v == PairView::Expired);
        assert!(r.lab.calls("phone_pair_reveal").is_empty());

        let r = rig_with(10_000, 60, M);
        r.lab.offers.lock().unwrap().push(offer("p1", "Fold"));
        r.flow.start();
        let (token, _, _) = compare(&r);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(r.flow.confirm(token), PairView::Expired);
        assert!(r.phones.view().phones.is_empty());
    }

    #[test]
    fn a_refusal_shows_our_words_and_never_the_labs() {
        for (action, status, want) in [
            ("phone_pair_open", 404, LAB_TOO_OLD),
            ("phone_pair_open", 403, REVOKED),
            ("phone_pair_open", 500, NO_LAB),
            ("phone_pair_open", 0, NO_LAB),
            ("phone_pair_reveal", 409, NOT_SENT),
            ("phone_pair_reveal", 500, NOT_SENT),
        ] {
            let r = rig();
            r.lab.offers.lock().unwrap().push(offer("p1", "Fold"));
            *r.lab.refuse.lock().unwrap() = Some((action, status));
            r.flow.start();
            let got = until(&r.flow, |v| matches!(v, PairView::Failed { .. }));
            assert_eq!(got, failed(want), "{action} {status}");
        }
        let r = rig_with(10_000, 10_000, "");
        r.flow.start();
        let got = until(&r.flow, |v| matches!(v, PairView::Failed { .. }));
        assert_eq!(got, failed(NOT_ENROLLED));
        assert!(r.lab.calls("phone_pair_open").is_empty());
    }

    #[test]
    fn a_failed_poll_is_tried_again() {
        let r = rig();
        *r.lab.refuse.lock().unwrap() = Some(("phone_pair_poll", 500));
        r.lab.offers.lock().unwrap().push(offer("p1", "Fold"));
        r.flow.start();
        std::thread::sleep(Duration::from_millis(60));
        assert!(matches!(r.flow.view(), PairView::Scan { .. }));
        *r.lab.refuse.lock().unwrap() = None;
        assert_eq!(compare(&r).1, "Fold");
    }
}
