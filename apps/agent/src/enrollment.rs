//! Enrollment with the Lab (build plan B4, server side A1).
//!
//! 1. Make a key pair; the private key goes to the key store.
//! 2. `POST /machines/enroll/start` with the public key, signed. The Lab
//!    answers with a short code that lasts 10 minutes.
//! 3. The owner approves the code in the dashboard and names the machine.
//! 4. `POST /machines/enroll/finish`, signed, until the Lab says approved
//!    (or expired). Save the machine id in `machine.json`.
//!
//! The machine id and name are not secret; the key never leaves the key
//! store. Reset removes both.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::identity::{KeyStore, MachineKey};
use crate::lane::{Lane, LOCAL_ONLY};

/// The Lab's `mcp` function. `/machines/**` routes live under it.
pub const LAB_BASE_URL: &str = "https://us-central1-project-626labs.cloudfunctions.net/mcp";
/// Where the machine id is saved in the Agent home folder.
pub const MACHINE_FILE: &str = "machine.json";
/// How often to ask whether the code was approved.
pub const FINISH_POLL_SECONDS: u64 = 3;

/// What the Agent saves once enrolled. camelCase on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineRecord {
    pub machine_id: String,
    pub name: String,
    pub enrolled_at_ms: u64,
}

/// One JSON POST to the Lab: the HTTP status and the parsed body.
pub trait LabTransport: Send + Sync {
    fn post_json(&self, path: &str, body: &Value) -> Result<(u16, Value), String>;
}

/// HTTPS to the Lab through `ureq`. Outbound only.
pub struct HttpsLab {
    lane: Lane,
    base: String,
    agent: ureq::Agent,
}

impl HttpsLab {
    pub fn new(lane: Lane, base: &str) -> Self {
        Self {
            lane,
            base: base.trim_end_matches('/').to_owned(),
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(20))
                .build(),
        }
    }
}

impl LabTransport for HttpsLab {
    fn post_json(&self, path: &str, body: &Value) -> Result<(u16, Value), String> {
        if !self.lane.may_call_lab() {
            return Err(LOCAL_ONLY.to_owned());
        }
        let url = format!("{}{path}", self.base);
        let result = self.agent.post(&url).send_json(body.clone());
        let response = match result {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(format!("the Lab could not be reached: {e}")),
        };
        let status = response.status();
        let json = response.into_json::<Value>().unwrap_or(Value::Null);
        Ok((status, json))
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A code waiting for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub enrollment_id: String,
    pub code: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishStatus {
    Pending,
    Approved(MachineRecord),
    Expired,
}

fn lab_error(status: u16, body: &Value) -> String {
    let text = body
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("no reason given");
    // The Lab's error text is plain; keep it short and on one line.
    let short: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    format!("the Lab answered {status}: {short}")
}

/// Asks the Lab for an enrollment code.
pub fn start(lab: &dyn LabTransport, key: &MachineKey, now: u64) -> Result<Started, String> {
    let public_key = key.public_key_b64();
    let ts = now.to_string();
    let body = json!({
        "publicKey": public_key,
        "timestamp": now,
        "signature": key.sign_b64("enroll-start", &[&public_key, &ts]),
    });
    let (status, json) = lab.post_json("/machines/enroll/start", &body)?;
    if status != 201 {
        return Err(lab_error(status, &json));
    }
    let field = |k: &str| json.get(k).and_then(Value::as_str).map(str::to_owned);
    match (field("enrollmentId"), field("code"), field("expiresAt")) {
        (Some(enrollment_id), Some(code), Some(expires_at)) => Ok(Started {
            enrollment_id,
            code,
            expires_at,
        }),
        _ => Err("the Lab's answer was missing the code".to_owned()),
    }
}

/// Asks once whether the code was approved.
pub fn finish(
    lab: &dyn LabTransport,
    key: &MachineKey,
    enrollment_id: &str,
    now: u64,
) -> Result<FinishStatus, String> {
    let ts = now.to_string();
    let body = json!({
        "enrollmentId": enrollment_id,
        "timestamp": now,
        "signature": key.sign_b64("enroll-finish", &[enrollment_id, &ts]),
    });
    let (status, json) = lab.post_json("/machines/enroll/finish", &body)?;
    match status {
        202 => Ok(FinishStatus::Pending),
        410 => Ok(FinishStatus::Expired),
        200 => {
            let machine_id = json.get("machineId").and_then(Value::as_str);
            let name = json.get("name").and_then(Value::as_str);
            match (machine_id, name) {
                (Some(id), Some(name)) if is_plain_id(id) => {
                    Ok(FinishStatus::Approved(MachineRecord {
                        machine_id: id.to_owned(),
                        name: name.chars().filter(|c| !c.is_control()).take(40).collect(),
                        enrolled_at_ms: now,
                    }))
                }
                _ => Err("the Lab's answer was missing the machine id".to_owned()),
            }
        }
        _ => Err(lab_error(status, &json)),
    }
}

fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn load_machine(home: &Path) -> Option<MachineRecord> {
    let text = fs::read_to_string(home.join(MACHINE_FILE)).ok()?;
    serde_json::from_str::<MachineRecord>(&text)
        .ok()
        .filter(|r| is_plain_id(&r.machine_id))
}

pub fn save_machine(home: &Path, record: &MachineRecord) -> io::Result<()> {
    crate::files::make_dir(home)?;
    let tmp = home.join("machine.json.tmp");
    crate::files::write(
        &tmp,
        serde_json::to_string_pretty(record).map_err(io::Error::other)?,
    )?;
    fs::rename(&tmp, home.join(MACHINE_FILE))
}

/// Wipes the key from the key store and the saved machine id.
pub fn reset(store: &dyn KeyStore, home: &Path) -> Result<(), String> {
    store.delete()?;
    forget_machine(home)
}

/// Removes the saved machine id. A missing file is not an error.
pub fn forget_machine(home: &Path) -> Result<(), String> {
    match fs::remove_file(home.join(MACHINE_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// The key to enroll with: a fresh one, saved before it is used, so a crash
/// between start and finish never leaves a code tied to a lost key.
pub fn fresh_key(store: &dyn KeyStore) -> Result<MachineKey, String> {
    // Never over a key that could not be read: the enrolled machine would be
    // lost. Only a read that says "there is none" lets a new key in.
    store.load()?;
    let key = MachineKey::generate()?;
    store.save(&key)?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::MemoryStore;
    use std::sync::Mutex;

    /// Records each call and answers from a script.
    struct FakeLab {
        calls: Mutex<Vec<(String, Value)>>,
        answers: Mutex<Vec<(u16, Value)>>,
    }

    impl FakeLab {
        fn new(answers: Vec<(u16, Value)>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                answers: Mutex::new(answers.into_iter().rev().collect()),
            }
        }
    }

    impl LabTransport for FakeLab {
        fn post_json(&self, path: &str, body: &Value) -> Result<(u16, Value), String> {
            self.calls
                .lock()
                .unwrap()
                .push((path.to_owned(), body.clone()));
            self.answers
                .lock()
                .unwrap()
                .pop()
                .ok_or_else(|| "no answer".to_owned())
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626labs-enroll-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn start_sends_the_signed_body_the_lab_expects() {
        let key = MachineKey::from_seed(std::array::from_fn(|i| i as u8 + 1));
        let lab = FakeLab::new(vec![(
            201,
            json!({"enrollmentId": "enr_1", "code": "ABCD-2345", "expiresAt": "2027-01-15T08:10:00.000Z"}),
        )]);
        let started = start(&lab, &key, NOW).unwrap();
        assert_eq!(started.code, "ABCD-2345");
        let (path, body) = lab.calls.lock().unwrap()[0].clone();
        assert_eq!(path, "/machines/enroll/start");
        // Same bytes as the Node vector in identity.rs.
        assert_eq!(
            body,
            json!({
                "publicKey": "ebVWLo/mVPlAeLES6KmLp5AfhTrmlb7X4OORC60ElmQ=",
                "timestamp": NOW,
                "signature": "gbh/mNhLxkHyhJVd+K9OgDxffiuNBoz+Twakxhm1R1A+2Lkh9xNGcJ5Y/4l6H9IL2QxL7XnUF8Iyeq/ndJhjBA=="
            })
        );
    }

    #[test]
    fn start_reports_the_lab_error_on_one_line() {
        let key = MachineKey::generate().unwrap();
        let lab = FakeLab::new(vec![(429, json!({"error": "Too many\ncodes waiting."}))]);
        assert_eq!(
            start(&lab, &key, NOW).unwrap_err(),
            "the Lab answered 429: Too manycodes waiting."
        );
    }

    #[test]
    fn finish_maps_pending_approved_and_expired() {
        let key = MachineKey::from_seed(std::array::from_fn(|i| i as u8 + 1));
        let lab = FakeLab::new(vec![
            (202, json!({"status": "pending"})),
            (
                200,
                json!({"status": "approved", "machineId": "m_Neb1", "name": "Neb"}),
            ),
            (410, json!({"status": "expired"})),
            (
                200,
                json!({"status": "approved", "machineId": "../evil", "name": "x"}),
            ),
        ]);
        assert_eq!(
            finish(&lab, &key, "enr_abc123", NOW),
            Ok(FinishStatus::Pending)
        );
        assert_eq!(
            finish(&lab, &key, "enr_abc123", NOW),
            Ok(FinishStatus::Approved(MachineRecord {
                machine_id: "m_Neb1".into(),
                name: "Neb".into(),
                enrolled_at_ms: NOW
            }))
        );
        assert_eq!(
            finish(&lab, &key, "enr_abc123", NOW),
            Ok(FinishStatus::Expired)
        );
        assert!(finish(&lab, &key, "enr_abc123", NOW).is_err());
        let (path, body) = lab.calls.lock().unwrap()[0].clone();
        assert_eq!(path, "/machines/enroll/finish");
        assert_eq!(
            body["signature"],
            "Gl5t3p63AsJJku+GO0Ill3ZSU7i1FXoQQjISpofrn67hOccg8WDmT4Z82B1T2E+3JsvBA3wbQfWnwNz2D5SzDw=="
        );
    }

    #[test]
    fn saves_the_machine_id_in_camel_case_and_reset_wipes_both() {
        let home = temp("save");
        let store = MemoryStore::default();
        let key = fresh_key(&store).unwrap();
        assert_eq!(
            store.load().unwrap().unwrap().public_key_b64(),
            key.public_key_b64()
        );
        let record = MachineRecord {
            machine_id: "m_Neb1".into(),
            name: "Neb".into(),
            enrolled_at_ms: NOW,
        };
        save_machine(&home, &record).unwrap();
        let text = fs::read_to_string(home.join(MACHINE_FILE)).unwrap();
        assert!(text.contains("\"machineId\"") && text.contains("\"enrolledAtMs\""));
        assert!(
            !text.contains(&key.public_key_b64()),
            "no key material in machine.json"
        );
        assert_eq!(load_machine(&home), Some(record));

        reset(&store, &home).unwrap();
        assert!(store.load().unwrap().is_none());
        assert_eq!(load_machine(&home), None);
        reset(&store, &home).unwrap();
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn ignores_a_damaged_machine_file() {
        let home = temp("damaged");
        fs::create_dir_all(&home).unwrap();
        fs::write(
            home.join(MACHINE_FILE),
            r#"{"machineId":"a b","name":"x","enrolledAtMs":1}"#,
        )
        .unwrap();
        assert_eq!(load_machine(&home), None);
        fs::write(home.join(MACHINE_FILE), "nope").unwrap();
        assert_eq!(load_machine(&home), None);
        let _ = fs::remove_dir_all(&home);
    }
}
