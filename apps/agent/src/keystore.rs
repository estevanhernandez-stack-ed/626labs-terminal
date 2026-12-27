//! The system's store for the two kinds of key the Agent keeps: the machine
//! key's seed and one seal key for each phone.
//!
//! This is the only file that names `keyring`. Logic takes a [`SecretStore`]
//! (get, set, delete by account name), so tests use a store in memory.
//! [`system_store`] is the one function that makes the real store, and the app
//! calls it at start-up only. A test on the source holds both rules.
//!
//! On Windows the store is Credential Manager. On macOS each key is a generic
//! password in the login Keychain, with no access group, no iCloud sync and
//! not in the data protection keychain (those need entitlements the app does
//! not have). After the person's first "Always Allow" this app reads it with
//! no question. To the Keychain an ad hoc signed or rebuilt program is a
//! different app, so the person is asked again. Any other system has no store:
//! every call is refused.
//!
//! No key, and no text of one, goes into an error.

use std::sync::Arc;

use crate::identity::KEYRING_SERVICE;

/// What the person reads as the name of the store.
pub const STORE_NAME: &str = if cfg!(windows) {
    "Credential Manager"
} else {
    "the Keychain"
};

/// Secrets by account name, under one service.
pub trait SecretStore: Send + Sync {
    /// `None` is "there is no such entry". An error is "it could not be read",
    /// which never means that there is none.
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    /// Deleting a missing entry is not an error.
    fn delete(&self, account: &str) -> Result<(), String>;
}

/// The system's own store. Only [`system_store`] makes the app's one.
pub struct SystemKeyStore {
    service: &'static str,
}

/// The real store. Called from the app's start-up only, never from a test.
pub fn system_store() -> Arc<SystemKeyStore> {
    Arc::new(SystemKeyStore {
        service: KEYRING_SERVICE,
    })
}

#[cfg(any(windows, target_os = "macos"))]
impl SystemKeyStore {
    fn entry(&self, account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(self.service, account).map_err(words)
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl SecretStore for SystemKeyStore {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        match self.entry(account)?.get_password() {
            Ok(text) => Ok(Some(text)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(words(e)),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.entry(account)?.set_password(secret).map_err(words)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        match self.entry(account)?.delete_credential() {
            // keyring drops the result of the macOS delete, so look again:
            // a reset must not say that a key is gone while it is there.
            #[cfg(target_os = "macos")]
            Ok(()) => gone(self.get(account)),
            #[cfg(windows)]
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(words(e)),
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
const NO_STORE: &str = "this system has no key store that the Agent can use";

#[cfg(not(any(windows, target_os = "macos")))]
impl SecretStore for SystemKeyStore {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        let _ = self.service;
        Err(NO_STORE.to_owned())
    }

    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Err(NO_STORE.to_owned())
    }

    fn delete(&self, _: &str) -> Result<(), String> {
        Err(NO_STORE.to_owned())
    }
}

#[cfg(any(test, target_os = "macos"))]
fn gone(after: Result<Option<String>, String>) -> Result<(), String> {
    match after? {
        None => Ok(()),
        Some(_) => Err("the key is still in the Keychain".to_owned()),
    }
}

#[cfg(windows)]
fn words(e: keyring::Error) -> String {
    e.to_string()
}

/// Fixed words for a macOS error. keyring's own text is not passed on.
#[cfg(target_os = "macos")]
fn words(e: keyring::Error) -> String {
    let status = match &e {
        keyring::Error::PlatformFailure(cause) | keyring::Error::NoStorageAccess(cause) => cause
            .downcast_ref::<security_framework::base::Error>()
            .map(|c| c.code()),
        _ => None,
    };
    match status {
        Some(status) => status_words(status),
        None => "the Keychain entry could not be used".to_owned(),
    }
}

/// A macOS status as a phrase that fits after a colon.
#[cfg(any(test, target_os = "macos"))]
fn status_words(status: i32) -> String {
    match status {
        // errSecUserCanceled, errSecAuthFailed
        -128 | -25293 => "the request to use the Keychain was denied".to_owned(),
        // errSecInteractionNotAllowed, errSecInteractionRequired
        -25308 | -25315 => "macOS could not ask you about the Keychain now, so unlock this Mac \
                            and try again"
            .to_owned(),
        // errSecNotAvailable, errSecNoSuchKeychain, errSecInvalidKeychain
        -25291 | -25294 | -25295 => "the login Keychain is locked or not available".to_owned(),
        other => format!("the Keychain refused (macOS status {other})"),
    }
}

/// A store in memory, for tests. It counts the writes, and its reads can be
/// made to fail.
#[cfg(test)]
#[derive(Default)]
pub struct MemorySecrets {
    pub entries: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub read_fails: std::sync::Mutex<Option<String>>,
    pub reads: std::sync::atomic::AtomicUsize,
    pub writes: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl SecretStore for MemorySecrets {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match self.read_fails.lock().unwrap().clone() {
            Some(why) => Err(why),
            None => Ok(self.entries.lock().unwrap().get(account).cloned()),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut entries = self.entries.lock().unwrap();
        entries.insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    /// Every Rust file of the Agent, with its path under `src`.
    fn sources(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, root, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
                out.push((name.replace('\\', "/"), text));
            }
        }
    }

    /// A test that reached the real store would read or write the person's
    /// Keychain. The needles are joined here so this file's test does not
    /// count itself.
    #[test]
    fn one_place_makes_the_real_store() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = Vec::new();
        sources(&root, &root, &mut all);
        assert!(all.len() > 20);
        let entry = ["keyring", "::"].concat();
        let make = ["system_", "store("].concat();
        let build = ["SystemKey", "Store {\n"].concat();
        for (name, text) in &all {
            let count = |needle: &str| text.matches(needle).count();
            assert_eq!(count(&entry) > 0, name == "keystore.rs", "{name}");
            let calls = match name.as_str() {
                // The definition, and the call at start-up.
                "keystore.rs" | "lib.rs" => 1,
                _ => 0,
            };
            assert_eq!(count(&make), calls, "{name}");
            if name != "keystore.rs" {
                assert_eq!(count(&build), 0, "{name}");
            }
        }
        // In lib.rs it is in the function that makes it for the Lab lane
        // only, and start-up calls that function once.
        let lib = &all.iter().find(|(n, _)| n == "lib.rs").unwrap().1;
        let start = lib.find("\nfn start_parts(").unwrap();
        let parts = &lib[start..start + lib[start..].find("\n}\n").unwrap()];
        assert_eq!(parts.matches(&make).count(), 1);
        let run = &lib[lib.find("pub fn run() {").unwrap()..lib.find("\nmod tests {").unwrap()];
        assert_eq!(run.matches("start_parts(").count(), 1);

        // Here: the app's one, and the self test's own service. Each test
        // that builds it is ignored.
        let here = &all.iter().find(|(n, _)| n == "keystore.rs").unwrap().1;
        let real = &here[here.find(&["mod real_", "keychain {"].concat()).unwrap()..];
        assert_eq!(
            real.matches(&["#[te", "st]"].concat()).count(),
            real.matches(&["#[ign", "ore ="].concat()).count()
        );
        assert_eq!(here.matches(&["service: SELF", "TEST"].concat()).count(), 1);
        assert_eq!(
            here.matches(&["service: KEYRING", "_SERVICE"].concat())
                .count(),
            1
        );
    }

    #[test]
    fn a_delete_is_done_only_when_the_entry_is_gone() {
        assert_eq!(gone(Ok(None)), Ok(()));
        assert!(gone(Ok(Some("x".into()))).is_err());
        assert_eq!(gone(Err("denied".into())), Err("denied".into()));
    }

    #[test]
    fn each_macos_status_has_its_own_plain_words() {
        let denied = status_words(-128);
        let no_one = status_words(-25308);
        let locked = status_words(-25291);
        assert_eq!(status_words(-25293), denied);
        assert_eq!(status_words(-25315), no_one);
        assert!(denied != no_one && no_one != locked && locked != denied);
        assert_eq!(status_words(-50), "the Keychain refused (macOS status -50)");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_keyring_error_keeps_only_its_status() {
        let cause = security_framework::base::Error::from_code(-128);
        assert_eq!(
            words(keyring::Error::PlatformFailure(Box::new(cause))),
            status_words(-128)
        );
        let secret = b"not-a-real-secret".to_vec();
        assert_eq!(
            words(keyring::Error::BadEncoding(secret)),
            "the Keychain entry could not be used"
        );
    }

    /// These use the real login Keychain, under a service that cannot meet
    /// the app's, and remove what they write.
    #[cfg(target_os = "macos")]
    mod real_keychain {
        use super::*;

        const SELFTEST: &str = "626labs-agent-selftest";

        fn store() -> SystemKeyStore {
            SystemKeyStore { service: SELFTEST }
        }

        fn round_trip(account: &str) {
            let s = store();
            s.delete(account).unwrap();
            s.set(account, "first").unwrap();
            s.set(account, "second").unwrap();
            assert_eq!(s.get(account).unwrap().as_deref(), Some("second"));
            s.delete(account).unwrap();
            assert_eq!(s.get(account).unwrap(), None);
        }

        #[test]
        #[ignore = "touches the real login Keychain; a person runs it by hand, never an agent"]
        fn a_machine_key_entry_round_trips() {
            round_trip(crate::identity::KEYRING_USER);
        }

        #[test]
        #[ignore = "touches the real login Keychain; a person runs it by hand, never an agent"]
        fn a_phone_seal_entry_round_trips() {
            round_trip("phone-seal-selftest");
        }

        #[test]
        #[ignore = "touches the real login Keychain; a person runs it by hand, never an agent"]
        fn a_missing_entry_is_none_and_deletes_quietly() {
            let s = store();
            assert_eq!(s.get("never-written").unwrap(), None);
            s.delete("never-written").unwrap();
        }
    }
}
