//! Signed calls to the Lab as an enrolled machine (build plan B5, server A2).
//!
//! Every call is `POST /machines/call/{tool}` with four headers. The signature
//! covers the method, the path, the machine id, a timestamp, a single-use
//! nonce and the SHA-256 of the exact body bytes sent, so the Lab can refuse a
//! replay, a stale request and an edited body.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::enrollment::now_ms;
use crate::identity::MachineKey;
use crate::lane::{Lane, LOCAL_ONLY};

/// The route prefix the Lab serves machine calls on.
pub const CALL_PREFIX: &str = "/machines/call/";

/// The four authentication headers of one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedHeaders {
    pub machine: String,
    pub timestamp: String,
    pub nonce: String,
    pub signature: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Signs one request exactly as the Lab's `requestMessage` rebuilds it.
pub fn sign_request(
    key: &MachineKey,
    machine_id: &str,
    path: &str,
    body: &str,
    timestamp_ms: u64,
    nonce: &str,
) -> SignedHeaders {
    let timestamp = timestamp_ms.to_string();
    let body_hash = sha256_hex(body.as_bytes());
    let signature = key.sign_b64(
        "request",
        &["POST", path, machine_id, &timestamp, nonce, &body_hash],
    );
    SignedHeaders {
        machine: machine_id.to_owned(),
        timestamp,
        nonce: nonce.to_owned(),
        signature,
    }
}

/// A fresh nonce: 24 random bytes, base64url without padding (32 characters
/// of `[A-Za-z0-9_-]`, inside the Lab's 16 to 64).
pub fn new_nonce() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("no randomness: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// One tool call: the HTTP status and the parsed body.
pub trait MachineTransport: Send + Sync {
    fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String>;
}

/// HTTPS to the Lab through `ureq`. Outbound only.
pub struct HttpsMachine {
    lane: Lane,
    base: String,
    machine_id: String,
    key: MachineKey,
    agent: ureq::Agent,
}

impl HttpsMachine {
    pub fn new(lane: Lane, base: &str, machine_id: String, key: MachineKey) -> Self {
        Self {
            lane,
            base: base.trim_end_matches('/').to_owned(),
            machine_id,
            key,
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(20))
                .build(),
        }
    }
}

impl MachineTransport for HttpsMachine {
    fn call(&self, tool: &str, body: &Value) -> Result<(u16, Value), String> {
        if !self.lane.may_call_lab() {
            return Err(LOCAL_ONLY.to_owned());
        }
        let path = format!("{CALL_PREFIX}{tool}");
        // Serialized once: these exact bytes are hashed and sent.
        let text = serde_json::to_string(body).map_err(|e| e.to_string())?;
        let h = sign_request(
            &self.key,
            &self.machine_id,
            &path,
            &text,
            now_ms(),
            &new_nonce()?,
        );
        let result = self
            .agent
            .post(&format!("{}{path}", self.base))
            .set("Content-Type", "application/json")
            .set("X-626-Machine", &h.machine)
            .set("X-626-Timestamp", &h.timestamp)
            .set("X-626-Nonce", &h.nonce)
            .set("X-626-Signature", &h.signature)
            .send_string(&text);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> MachineKey {
        let mut seed = [0u8; 32];
        for (i, b) in seed.iter_mut().enumerate() {
            *b = i as u8 + 1;
        }
        MachineKey::from_seed(seed)
    }

    #[test]
    fn signature_matches_the_labs_node_vector() {
        // Made with Node's crypto.sign over the Lab's requestMessage, same seed.
        let h = sign_request(
            &test_key(),
            "m_abc123",
            "/machines/call/poll_ide_commands",
            "{\"machine\":\"\"}",
            1_800_000_000_000,
            "nonce_0123456789abcdef",
        );
        assert_eq!(
            h.signature,
            "4Fp7EfyeTWPL/UAtyeV9cfHON+Bj04IK9jJpwrXKdXGHZNfpQdRYONREROJRoQOfQfPwX9KX09Ku5qZiJoM1Cw=="
        );
        assert_eq!(h.timestamp, "1800000000000");
        assert_eq!(h.machine, "m_abc123");
    }

    #[test]
    fn body_hash_is_lowercase_hex_sha256() {
        assert_eq!(
            sha256_hex(b"{\"machine\":\"\"}"),
            "0efbb6ba80b521031bbeb69e1173e120d0cd6399773eee888ed58b59742f156a"
        );
    }

    #[test]
    fn a_changed_body_changes_the_signature() {
        let a = sign_request(&test_key(), "m", "/p", "{}", 1, "nonce_0123456789abcdef");
        let b = sign_request(&test_key(), "m", "/p", "{ }", 1, "nonce_0123456789abcdef");
        assert_ne!(a.signature, b.signature);
    }

    #[test]
    fn nonces_fit_the_labs_shape_and_differ() {
        let a = new_nonce().unwrap();
        let b = new_nonce().unwrap();
        assert_ne!(a, b);
        for n in [a, b] {
            assert!((16..=64).contains(&n.len()));
            assert!(n
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'));
        }
    }
}
