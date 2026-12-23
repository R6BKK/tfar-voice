//! How a player's program identifies itself. It has a key pair of its own, and shows that it
//! knows the password without sending it. Both are bound to the connection (see
//! `acre2_voice_proto::LOGIN_LABEL`), so nobody can pass a login on to another server.

use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use ring::{digest, hmac, pbkdf2};
use serde::{Deserialize, Serialize};

const ROUNDS: std::num::NonZeroU32 = std::num::NonZeroU32::new(100_000).expect("not zero");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The program's version.
    pub version: String,
    pub name: String,
    pub key: [u8; 32],
    pub signature: Vec<u8>,
    pub password: Option<[u8; 32]>,
    /// A pass from an Arma server on this voice server.
    pub pass: Option<String>,
    /// The channel they were in last time.
    pub channel: Option<u32>,
}

impl Login {
    /// Whether whoever sent this owns the key.
    #[must_use]
    pub fn is_genuine(&self, binding: &[u8; 32]) -> bool {
        UnparsedPublicKey::new(&ED25519, &self.key).verify(binding, &self.signature).is_ok()
    }

    /// The program's ID.
    #[must_use]
    pub fn id(&self) -> String {
        key_id(&self.key)
    }
}

/// Short ID of a program, never mistaken for a Steam ID.
#[must_use]
pub fn key_id(key: &[u8]) -> String {
    let hash = digest::digest(&digest::SHA256, key);
    format!("p-{}", hex(&hash.as_ref()[..10]))
}

#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 16 random bytes in hex.
#[must_use]
pub fn secret() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("random numbers");
    hex(&b)
}

/// The program's key pair.
pub struct Identity(Ed25519KeyPair);

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", key_id(self.0.public_key().as_ref()))
    }
}

impl Identity {
    /// A new key pair, and what to store of it.
    #[must_use]
    pub fn generate() -> (Self, Vec<u8>) {
        let stored = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("random numbers");
        let stored = stored.as_ref().to_vec();
        (Self::load(&stored).expect("just made"), stored)
    }

    #[must_use]
    pub fn load(stored: &[u8]) -> Option<Self> {
        Ed25519KeyPair::from_pkcs8(stored).ok().map(Self)
    }

    /// Fills in the key and signs.
    #[must_use]
    pub fn sign(&self, mut login: Login, binding: &[u8; 32]) -> Login {
        login.key = self.0.public_key().as_ref().try_into().expect("32 bytes");
        login.signature = self.0.sign(binding).as_ref().to_vec();
        login
    }
}

/// What both ends make of the password. Slow on purpose, and different for every server.
#[must_use]
pub fn password_key(password: &str, server: &[u8; 32]) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, server, password.trim().as_bytes(), &mut out);
    out
}

/// Shows on this connection that we know the password.
#[must_use]
pub fn password_proof(key: &[u8; 32], binding: &[u8; 32]) -> [u8; 32] {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), binding);
    tag.as_ref().try_into().expect("32 bytes")
}

#[must_use]
pub fn password_ok(key: &[u8; 32], binding: &[u8; 32], proof: &[u8; 32]) -> bool {
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, key), binding, proof).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Login {
        Login {
            version: "1".into(),
            name: "Anna".into(),
            key: [0; 32],
            signature: Vec::new(),
            password: None,
            pass: None,
            channel: None,
        }
    }

    #[test]
    fn a_login_only_works_on_its_own_connection() {
        let (id, stored) = Identity::generate();
        let l = id.sign(login(), &[1; 32]);
        assert!(l.is_genuine(&[1; 32]));
        assert!(!l.is_genuine(&[2; 32]), "someone passed it on");
        let again = Identity::load(&stored).unwrap().sign(login(), &[3; 32]);
        assert_eq!(again.id(), l.id(), "the same program after a restart");
        let stolen = Login { key: Identity::generate().0.sign(login(), &[1; 32]).key, ..l };
        assert!(!stolen.is_genuine(&[1; 32]), "with someone else's name on it");
        assert!(!crate::is_uid(&again.id()));
    }

    #[test]
    fn passwords() {
        let key = password_key(" geheim ü\n", &[7; 32]);
        assert_eq!(key, password_key("geheim ü", &[7; 32]), "spaces from copying don't matter");
        assert_ne!(key, password_key("geheim ü", &[8; 32]), "worth nothing on another server");
        let proof = password_proof(&key, &[1; 32]);
        assert!(password_ok(&key, &[1; 32], &proof));
        assert!(!password_ok(&key, &[2; 32], &proof), "worth nothing on another connection");
        assert!(!password_ok(&password_key("Geheim ü", &[7; 32]), &[1; 32], &proof));
    }
}
