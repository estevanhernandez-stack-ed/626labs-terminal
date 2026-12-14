//! The machine's Ed25519 key.
//!
//! The private key (its 32-byte seed) lives in Windows Credential Manager
//! through `keyring`, never in a file, a log or the policy. Only the public key
//! leaves the machine. Messages match the Lab's `signedMessage`: the purpose
//! `626labs-machine-<purpose>`, then each part, joined by newlines.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};

/// The Credential Manager target: service and user name.
pub const KEYRING_SERVICE: &str = "626labs-agent";
pub const KEYRING_USER: &str = "machine-key";

/// The bytes the Lab verifies for a signature.
pub fn signed_message(purpose: &str, parts: &[&str]) -> Vec<u8> {
    let mut all = vec![format!("626labs-machine-{purpose}")];
    all.extend(parts.iter().map(|p| (*p).to_owned()));
    all.join("\n").into_bytes()
}

pub struct MachineKey(SigningKey);

impl MachineKey {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self(SigningKey::from_bytes(&seed))
    }

    /// A new key from the operating system's random source.
    pub fn generate() -> Result<Self, String> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|e| format!("no randomness: {e}"))?;
        Ok(Self::from_seed(seed))
    }

    fn seed(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// The public key as the Lab stores it: base64 of the raw 32 bytes.
    pub fn public_key_b64(&self) -> String {
        B64.encode(self.0.verifying_key().to_bytes())
    }

    /// A base64 signature over `signed_message(purpose, parts)`.
    pub fn sign_b64(&self, purpose: &str, parts: &[&str]) -> String {
        B64.encode(self.0.sign(&signed_message(purpose, parts)).to_bytes())
    }
}

/// Where the private key is kept. Credential Manager in the app; memory in tests.
pub trait KeyStore: Send + Sync {
    fn load(&self) -> Result<Option<MachineKey>, String>;
    fn save(&self, key: &MachineKey) -> Result<(), String>;
    fn delete(&self) -> Result<(), String>;
}

/// Windows Credential Manager (generic credential) through `keyring`.
pub struct CredentialManager;

impl CredentialManager {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())
    }
}

fn decode_seed(text: &str) -> Option<[u8; 32]> {
    B64.decode(text.trim()).ok()?.try_into().ok()
}

impl KeyStore for CredentialManager {
    fn load(&self) -> Result<Option<MachineKey>, String> {
        match Self::entry()?.get_password() {
            Ok(text) => Ok(decode_seed(&text).map(MachineKey::from_seed)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, key: &MachineKey) -> Result<(), String> {
        Self::entry()?
            .set_password(&B64.encode(key.seed()))
            .map_err(|e| e.to_string())
    }

    fn delete(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A key store in memory, for tests.
#[derive(Default)]
pub struct MemoryStore(std::sync::Mutex<Option<[u8; 32]>>);

impl KeyStore for MemoryStore {
    fn load(&self) -> Result<Option<MachineKey>, String> {
        Ok(self.0.lock().unwrap().map(MachineKey::from_seed))
    }
    fn save(&self, key: &MachineKey) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.seed());
        Ok(())
    }
    fn delete(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_1_to_32() -> [u8; 32] {
        std::array::from_fn(|i| i as u8 + 1)
    }

    // The vector was made with Node's crypto.sign, the code the Lab verifies
    // with (mcp-server/src/machines/machineCrypto.ts). Ed25519 is
    // deterministic, so equal bytes prove the two sides agree on the format.
    #[test]
    fn matches_the_lab_signature_format() {
        let key = MachineKey::from_seed(seed_1_to_32());
        assert_eq!(
            key.public_key_b64(),
            "ebVWLo/mVPlAeLES6KmLp5AfhTrmlb7X4OORC60ElmQ="
        );
        let pk = key.public_key_b64();
        assert_eq!(
            key.sign_b64("enroll-start", &[&pk, "1800000000000"]),
            "gbh/mNhLxkHyhJVd+K9OgDxffiuNBoz+Twakxhm1R1A+2Lkh9xNGcJ5Y/4l6H9IL2QxL7XnUF8Iyeq/ndJhjBA=="
        );
        assert_eq!(
            key.sign_b64("enroll-finish", &["enr_abc123", "1800000000000"]),
            "Gl5t3p63AsJJku+GO0Ill3ZSU7i1FXoQQjISpofrn67hOccg8WDmT4Z82B1T2E+3JsvBA3wbQfWnwNz2D5SzDw=="
        );
    }

    #[test]
    fn builds_the_message_with_newlines() {
        assert_eq!(
            signed_message("request", &["POST", "/x"]),
            b"626labs-machine-request\nPOST\n/x".to_vec()
        );
    }

    #[test]
    fn generates_distinct_keys() {
        let a = MachineKey::generate().unwrap();
        let b = MachineKey::generate().unwrap();
        assert_ne!(a.public_key_b64(), b.public_key_b64());
    }

    #[test]
    fn a_store_round_trips_and_deletes() {
        let store = MemoryStore::default();
        assert!(store.load().unwrap().is_none());
        let key = MachineKey::from_seed(seed_1_to_32());
        store.save(&key).unwrap();
        assert_eq!(
            store.load().unwrap().unwrap().public_key_b64(),
            key.public_key_b64()
        );
        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[test]
    fn rejects_a_damaged_seed() {
        assert!(decode_seed("not base64!").is_none());
        assert!(decode_seed(&B64.encode([1u8; 31])).is_none());
        assert!(decode_seed(&B64.encode([1u8; 32])).is_some());
    }
}
