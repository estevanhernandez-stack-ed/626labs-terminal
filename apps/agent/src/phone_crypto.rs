//! The bytes of phone pairing (docs/phone-approvals.md, sections 3 and 4).
//!
//! Every list of fields is encoded one way: each field is an unsigned 64-bit
//! little-endian length, then its bytes, so no two lists encode alike. The
//! first field names the purpose, so bytes made for one use never pass for
//! another. `tests/phone-vectors.json` pins all of it; a Node script that
//! shares no code with this file makes that file.
//!
//! Nothing here reads a file, calls the Lab or writes a log.

use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD};
use base64::Engine;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::pkcs8::{DecodePublicKey, EncodePublicKey};
use sha2::{Digest, Sha256};

const PAIRING_SALT: &[u8] = b"626labs-phone-pairing-v1";
const OFFER_TAG: &[u8] = b"626labs-phone-pair-offer-v1";
const DIGITS_TAG: &[u8] = b"626labs-phone-pair-digits-v1";
const MAC_BYTES: usize = 32;
/// A P-256 public key as Android exports it (SubjectPublicKeyInfo, DER).
const SPKI_BYTES: usize = 91;
/// The Lab's own limit on a pairing message, in characters.
const MAX_MESSAGE_CHARS: usize = 4096;
pub const MAX_NAME_CHARS: usize = 60;

/// Appends one field: its length, then its bytes.
fn put(buf: &mut Vec<u8>, field: &[u8]) {
    buf.extend_from_slice(&(field.len() as u64).to_le_bytes());
    buf.extend_from_slice(field);
}

pub fn fields(all: &[&[u8]]) -> Vec<u8> {
    let mut buf = Vec::new();
    for f in all {
        put(&mut buf, f);
    }
    buf
}

/// Splits exactly `N` fields. `None` for a short, long or overrun buffer.
fn split<const N: usize>(mut bytes: &[u8]) -> Option<[&[u8]; N]> {
    let mut out = [&[][..]; N];
    for slot in &mut out {
        let (head, rest) = bytes.split_at_checked(8)?;
        let len = usize::try_from(u64::from_le_bytes(head.try_into().ok()?)).ok()?;
        (*slot, bytes) = rest.split_at_checked(len)?;
    }
    bytes.is_empty().then_some(out)
}

/// An id the Lab gave a phone: it becomes part of a credential's name.
pub fn phone_id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A name a person can read and that cannot pose as other text.
pub fn name_ok(name: &str) -> bool {
    (1..=MAX_NAME_CHARS).contains(&name.chars().count())
        && name.trim() == name
        && !name.chars().any(char::is_control)
        && !pipe::text::has_hidden(name)
}

/// The key as base64 of its one canonical form: P-256, on the curve, not
/// compressed. Anything that encodes back differently is refused.
pub fn public_key_b64(der: &[u8]) -> Option<String> {
    let key = p256::PublicKey::from_public_key_der(der).ok()?;
    let again = key.to_public_key_der().ok()?;
    (der.len() == SPKI_BYTES && again.as_bytes() == der).then(|| B64.encode(der))
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| format!("no randomness: {e}"))?;
    Ok(b)
}

/// The two secrets of one pairing. In memory only: the QR code carries `s`
/// to the phone, and the Lab sees `r` only after a phone has committed to
/// its keys.
pub struct PairSecrets {
    s: [u8; 32],
    r: [u8; 32],
}

/// What a phone offered, once its MAC was good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub phone_id: String,
    pub name: String,
    /// Signs answers, with a fingerprint each time.
    pub approval_key: String,
    /// Signs the phone's calls to the Lab. Never accepted for an answer.
    pub lab_key: String,
    /// The bytes under the MAC; the 6 digits are made over them.
    body: Vec<u8>,
}

impl PairSecrets {
    pub fn generate() -> Result<Self, String> {
        Ok(Self {
            s: random_bytes()?,
            r: random_bytes()?,
        })
    }

    #[cfg(test)]
    pub fn from_parts(s: [u8; 32], r: [u8; 32]) -> Self {
        Self { s, r }
    }

    fn derive(&self, info: &[&[u8]]) -> [u8; 32] {
        let mut out = [0u8; 32];
        Hkdf::<Sha256>::new(Some(PAIRING_SALT), &self.s)
            .expand(&fields(info), &mut out)
            .expect("32 bytes is a valid HKDF length");
        out
    }

    /// The text of the QR code: version, machine id, `s`, SHA-256 of `r`.
    pub fn qr_text(&self, machine_id: &str) -> String {
        format!(
            "626labs-pair:1:{machine_id}:{}:{}",
            URL_SAFE_NO_PAD.encode(self.s),
            URL_SAFE_NO_PAD.encode(Sha256::digest(self.r))
        )
    }

    /// Reads a phone's message. `stamped_id` is the phone id the Lab took from
    /// the phone's sign-in; the phone's own word for it is under the MAC, and
    /// the two must agree. `None` for anything that is not right.
    pub fn read_offer(&self, machine_id: &str, stamped_id: &str, message: &str) -> Option<Offer> {
        if message.len() > MAX_MESSAGE_CHARS {
            return None;
        }
        let bytes = B64.decode(message).ok()?;
        let (body, mac) = bytes.split_at_checked(bytes.len().checked_sub(MAC_BYTES)?)?;
        let key = self.derive(&[b"mac", machine_id.as_bytes()]);
        let mut hmac = <Hmac<Sha256> as Mac>::new_from_slice(&key).ok()?;
        hmac.update(body);
        // Constant time. Nothing in the body is looked at before this.
        hmac.verify_slice(mac).ok()?;

        let [tag, machine, phone, name, approval, lab] = split::<6>(body)?;
        let phone_id = std::str::from_utf8(phone).ok()?;
        let name = std::str::from_utf8(name).ok()?;
        if tag != OFFER_TAG
            || machine != machine_id.as_bytes()
            || phone_id != stamped_id
            || !phone_id_ok(phone_id)
            || !name_ok(name)
            // One key must not do both jobs (section 3).
            || approval == lab
        {
            return None;
        }
        Some(Offer {
            phone_id: phone_id.to_owned(),
            name: name.to_owned(),
            approval_key: public_key_b64(approval)?,
            lab_key: public_key_b64(lab)?,
            body: body.to_vec(),
        })
    }

    /// The message that lets the phone check the commitment.
    pub fn reveal(&self) -> String {
        B64.encode(self.r)
    }

    /// The 6 digits both screens show.
    pub fn digits(&self, offer: &Offer) -> String {
        let hash = Sha256::digest(fields(&[DIGITS_TAG, &self.r, &offer.body]));
        let n = u64::from_be_bytes(hash[..8].try_into().expect("8 of 32 bytes"));
        format!("{:06}", n % 1_000_000)
    }

    /// The key that seals requests for this phone (section 5.1).
    pub fn seal_key(&self, machine_id: &str, phone_id: &str) -> [u8; 32] {
        self.derive(&[b"seal", machine_id.as_bytes(), phone_id.as_bytes()])
    }
}

/// The shared vectors, and the phone's half of pairing for tests.
#[cfg(test)]
pub mod vectors {
    use super::*;
    use serde_json::Value;

    pub fn pairing(i: usize) -> Value {
        let all: Value = serde_json::from_str(include_str!("../tests/phone-vectors.json")).unwrap();
        all["pairing"][i].clone()
    }

    pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
        v[key].as_str().unwrap()
    }

    pub fn bytes32(v: &Value, key: &str) -> [u8; 32] {
        B64.decode(text(v, key)).unwrap().try_into().unwrap()
    }

    /// A phone's message with a good MAC around any body.
    pub fn with_mac(me: &PairSecrets, machine_id: &str, mut body: Vec<u8>) -> String {
        let key = me.derive(&[b"mac", machine_id.as_bytes()]);
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key).unwrap();
        mac.update(&body);
        body.extend_from_slice(&mac.finalize().into_bytes());
        B64.encode(body)
    }

    /// The message of a phone that scanned the QR code, with vector keys.
    pub fn offer(me: &PairSecrets, machine_id: &str, phone_id: &str, name: &str) -> String {
        let v = pairing(0);
        let [a, b] = ["approvalKey", "labKey"].map(|k| B64.decode(text(&v, k)).unwrap());
        let body = fields(&[
            OFFER_TAG,
            machine_id.as_bytes(),
            phone_id.as_bytes(),
            name.as_bytes(),
            &a,
            &b,
        ]);
        with_mac(me, machine_id, body)
    }
}

#[cfg(test)]
mod tests {
    use super::vectors::{bytes32, pairing, text, with_mac};
    use super::*;
    use serde_json::Value;

    fn secrets(v: &Value) -> PairSecrets {
        PairSecrets::from_parts(bytes32(v, "s"), bytes32(v, "r"))
    }

    #[test]
    fn every_value_matches_the_node_vectors() {
        for v in [pairing(0), pairing(1)] {
            let (me, machine) = (secrets(&v), text(&v, "machineId"));
            assert_eq!(me.qr_text(machine), text(&v, "qr"));
            let offer = me
                .read_offer(machine, text(&v, "phoneId"), text(&v, "offer"))
                .unwrap();
            assert_eq!(offer.name, text(&v, "name"));
            assert_eq!(offer.approval_key, text(&v, "approvalKey"));
            assert_eq!(offer.lab_key, text(&v, "labKey"));
            assert_eq!(me.digits(&offer), text(&v, "digits"));
            assert_eq!(me.reveal(), text(&v, "r"));
            assert_eq!(
                me.seal_key(machine, text(&v, "phoneId")),
                bytes32(&v, "sealKey")
            );
        }
    }

    #[test]
    fn an_offer_from_anyone_without_the_qr_code_is_refused() {
        let (v, other) = (pairing(0), pairing(1));
        let (me, machine, phone) = (secrets(&v), text(&v, "machineId"), text(&v, "phoneId"));
        let good = text(&v, "offer");
        // Made with another QR code's secret.
        assert!(me
            .read_offer(machine, phone, text(&other, "offer"))
            .is_none());
        // For another machine, or brought by another phone.
        assert!(me.read_offer("machine_other", phone, good).is_none());
        assert!(me.read_offer(machine, "phone_other", good).is_none());
        // Any one changed byte.
        let bytes = B64.decode(good).unwrap();
        for i in 0..bytes.len() {
            let mut b = bytes.clone();
            b[i] ^= 1;
            assert!(me.read_offer(machine, phone, &B64.encode(b)).is_none());
        }
        for bad in ["", "AAAA", "not base64!", &"A".repeat(5000)] {
            assert!(me.read_offer(machine, phone, bad).is_none());
        }
    }

    #[test]
    fn a_good_mac_does_not_excuse_bad_contents() {
        let v = pairing(0);
        let (me, machine, phone) = (secrets(&v), text(&v, "machineId"), text(&v, "phoneId"));
        let a = B64.decode(text(&v, "approvalKey")).unwrap();
        let b = B64.decode(text(&v, "labKey")).unwrap();
        let mut off_curve = a.clone();
        off_curve[90] ^= 1;
        let read = |tag: &[u8], mach: &str, id: &str, name: &str, x: &[u8], y: &[u8]| {
            let body = fields(&[tag, mach.as_bytes(), id.as_bytes(), name.as_bytes(), x, y]);
            me.read_offer(machine, phone, &with_mac(&me, machine, body))
        };
        assert!(read(OFFER_TAG, machine, phone, "Fold", &a, &b).is_some());
        assert!(read(DIGITS_TAG, machine, phone, "Fold", &a, &b).is_none());
        assert!(read(OFFER_TAG, "other", phone, "Fold", &a, &b).is_none());
        assert!(read(OFFER_TAG, machine, "other", "Fold", &a, &b).is_none());
        assert!(read(OFFER_TAG, machine, phone, "Fold", &a, &a).is_none());
        assert!(read(OFFER_TAG, machine, phone, "Fold", &off_curve, &b).is_none());
        assert!(read(OFFER_TAG, machine, phone, "Fold", &a, &b[..90]).is_none());
        for name in ["", " Fold", "Fo\nld", "Fold\u{202E}", &"x".repeat(61)] {
            let got = read(OFFER_TAG, machine, phone, name, &a, &b);
            assert!(got.is_none(), "{name:?}");
        }
        // A field too many, and a length that runs past the end.
        let mut extra = B64.decode(text(&v, "offer")).unwrap();
        extra.truncate(extra.len() - MAC_BYTES);
        put(&mut extra, b"more");
        for body in [extra, u64::MAX.to_le_bytes().to_vec(), Vec::new()] {
            let message = with_mac(&me, machine, body);
            assert!(me.read_offer(machine, phone, &message).is_none());
        }
    }

    #[test]
    fn the_digits_and_the_seal_key_depend_on_what_they_should() {
        let v = pairing(0);
        let (me, machine, phone) = (secrets(&v), text(&v, "machineId"), text(&v, "phoneId"));
        let offer = me.read_offer(machine, phone, text(&v, "offer")).unwrap();
        let other_r = PairSecrets::from_parts(me.s, [9; 32]);
        assert_ne!(me.digits(&offer), other_r.digits(&offer));
        // The Lab learns `r`, so the seal key must not come from it.
        let seal = me.seal_key(machine, phone);
        assert_eq!(seal, other_r.seal_key(machine, phone));
        assert_ne!(seal, me.seal_key(machine, "p2"));
        assert_ne!(seal, me.seal_key("m2", phone));
        let (a, b) = (
            PairSecrets::generate().unwrap(),
            PairSecrets::generate().unwrap(),
        );
        assert!(a.s != b.s && a.r != b.r && a.s != a.r);
    }
}
