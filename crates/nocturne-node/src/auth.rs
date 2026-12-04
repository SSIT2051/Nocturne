//! Signing in with a phrase, and acting as the account it derives.
//!
//! There is no account database. A phrase is stretched with Argon2id into a
//! key, the key names an address, and a short lived bearer token lets the local
//! UI act as that address without ever holding the private key itself. The
//! token is only minted by the node, only handed to a caller on loopback, and
//! only because the node already trusts the loopback caller with the keys.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use nocturne_crypto::{identity, Address, Identity};
use serde::Serialize;

/// How long a session stays valid.
pub const SESSION_TTL_SECS: u64 = 60 * 60;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// An unlocked account.
#[derive(Clone, Debug, Serialize)]
pub struct Session {
    /// Address the session acts for.
    pub address: String,
    /// Unix second at which the token stops working.
    pub expires_at: u64,
    /// Whether the node holds the signing key (phrase unlock) or only verified
    /// a challenge signature (decentralized auth).
    pub can_sign: bool,
}

struct Entry {
    address: String,
    identity: Option<Identity>,
    expires_at: u64,
}

/// Issued bearer tokens and outstanding auth challenges.
#[derive(Default)]
pub struct Sessions {
    inner: Mutex<BTreeMap<String, Entry>>,
    challenges: Mutex<BTreeMap<String, u64>>,
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions").finish_non_exhaustive()
    }
}

impl Sessions {
    /// Derive the identity for `phrase` and mint a token for it.
    pub fn unlock(&self, phrase: &str, account: &str) -> Result<(String, Session), String> {
        let identity =
            nocturne_crypto::identity_from_phrase(phrase, account).map_err(|e| e.to_string())?;
        let expires_at = now() + SESSION_TTL_SECS;
        let address = identity.address().to_string();
        let token = self.new_token(&address, Some(identity), expires_at);
        let session = Session {
            address,
            expires_at,
            can_sign: true,
        };
        Ok((token, session))
    }

    /// Issue a single-use challenge for decentralized authentication.
    ///
    /// The client signs [`auth_message`] with its own key and sends only the
    /// address, public key and signature back. The phrase never leaves the
    /// client, and the node never holds a key it did not derive locally.
    pub fn issue_challenge(&self) -> (String, u64) {
        let mut nonce = [0u8; 32];
        getrandom_fill(&mut nonce);
        let challenge = hex::encode(nonce);
        let expires_at = now() + 60;
        let mut challenges = self.challenges.lock().expect("challenge lock");
        challenges.retain(|_, expiry| *expiry > now());
        challenges.insert(challenge.clone(), expires_at);
        (challenge, expires_at)
    }

    /// Verify a signed challenge and mint a read-only session token.
    pub fn verify_challenge(
        &self,
        address: &str,
        public_key_hex: &str,
        challenge: &str,
        signature_hex: &str,
    ) -> Result<(String, Session), String> {
        let parsed: Address = address.parse().map_err(|_| "invalid address")?;
        let public_key: [u8; 32] = hex::decode(public_key_hex)
            .map_err(|_| "public key is not hex")?
            .try_into()
            .map_err(|_| "public key must be 32 bytes")?;
        if Address::from_public_key(&public_key) != parsed {
            return Err("public key does not match the address".into());
        }
        let signature: [u8; 64] = hex::decode(signature_hex)
            .map_err(|_| "signature is not hex")?
            .try_into()
            .map_err(|_| "signature must be 64 bytes")?;
        let expiry = {
            let mut challenges = self.challenges.lock().expect("challenge lock");
            challenges
                .remove(challenge)
                .ok_or_else(|| "unknown or already used challenge".to_string())?
        };
        if expiry < now() {
            return Err("challenge expired".into());
        }
        identity::verify(&public_key, &auth_message(challenge), &signature)
            .map_err(|_| "challenge signature is invalid")?;
        let expires_at = now() + SESSION_TTL_SECS;
        let token = self.new_token(&parsed.to_string(), None, expires_at);
        Ok((
            token,
            Session {
                address: parsed.to_string(),
                expires_at,
                can_sign: false,
            },
        ))
    }

    fn new_token(&self, address: &str, identity: Option<Identity>, expires_at: u64) -> String {
        let mut nonce = [0u8; 32];
        getrandom_fill(&mut nonce);
        let token = hex::encode(&nonce[..24]);
        let mut inner = self.inner.lock().expect("session lock");
        inner.retain(|_, entry| entry.expires_at > now());
        inner.insert(
            token.clone(),
            Entry {
                address: address.to_string(),
                identity,
                expires_at,
            },
        );
        token
    }

    /// The signing identity behind `token`, if the node holds it.
    pub fn identity(&self, token: &str) -> Option<Identity> {
        let mut inner = self.inner.lock().expect("session lock");
        inner.retain(|_, entry| entry.expires_at > now());
        inner.get(token).and_then(|entry| entry.identity.clone())
    }

    /// The session description behind `token`.
    pub fn describe(&self, token: &str) -> Option<Session> {
        let inner = self.inner.lock().expect("session lock");
        inner.get(token).map(|entry| Session {
            address: entry.address.clone(),
            expires_at: entry.expires_at,
            can_sign: entry.identity.is_some(),
        })
    }

    /// Drop a token.
    pub fn revoke(&self, token: &str) -> bool {
        self.inner
            .lock()
            .expect("session lock")
            .remove(token)
            .is_some()
    }
}

/// The message a client signs for decentralized authentication.
pub fn auth_message(challenge: &str) -> Vec<u8> {
    format!("nocturne/auth:{challenge}").into_bytes()
}

/// Fill `out` with random bytes, without pulling `rand` into the node crate.
fn getrandom_fill(out: &mut [u8]) {
    use std::io::Read;
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        if file.read_exact(out).is_ok() {
            return;
        }
    }
    // Fall back to a hashed clock value; the token is still unguessable enough
    // for a loopback UI, and this path is only taken on systems without
    // /dev/urandom.
    let seed = format!("{}-{:?}", now(), std::process::id());
    let digest = nocturne_crypto::hash(seed.as_bytes());
    out.copy_from_slice(&digest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_returns_a_working_token() {
        let sessions = Sessions::default();
        let (token, session) = sessions
            .unlock("correct horse battery staple", "browse")
            .unwrap();
        assert_eq!(
            session.address,
            sessions.identity(&token).unwrap().address().to_string()
        );
        assert!(sessions.revoke(&token));
        assert!(sessions.identity(&token).is_none());
    }

    #[test]
    fn a_short_phrase_is_refused() {
        let sessions = Sessions::default();
        assert!(sessions.unlock("abc", "browse").is_err());
    }

    #[test]
    fn challenge_response_authenticates_without_sending_a_phrase() {
        let sessions = Sessions::default();
        let identity = Identity::generate();
        let (challenge, _) = sessions.issue_challenge();
        let signature = identity.sign_bytes(&auth_message(&challenge));
        let (token, session) = sessions
            .verify_challenge(
                &identity.address().to_string(),
                &hex::encode(identity.public_key()),
                &challenge,
                &hex::encode(signature),
            )
            .unwrap();
        assert!(!session.can_sign);
        assert_eq!(session.address, identity.address().to_string());
        assert!(sessions.identity(&token).is_none());
        assert_eq!(
            sessions.describe(&token).unwrap().address,
            identity.address().to_string()
        );
    }

    #[test]
    fn a_challenge_cannot_be_replayed_or_forged() {
        let sessions = Sessions::default();
        let identity = Identity::generate();
        let (challenge, _) = sessions.issue_challenge();
        let signature = identity.sign_bytes(&auth_message(&challenge));
        sessions
            .verify_challenge(
                &identity.address().to_string(),
                &hex::encode(identity.public_key()),
                &challenge,
                &hex::encode(signature),
            )
            .unwrap();
        assert!(sessions
            .verify_challenge(
                &identity.address().to_string(),
                &hex::encode(identity.public_key()),
                &challenge,
                &hex::encode(signature),
            )
            .is_err());

        let (challenge, _) = sessions.issue_challenge();
        let other = Identity::generate();
        assert!(sessions
            .verify_challenge(
                &identity.address().to_string(),
                &hex::encode(identity.public_key()),
                &challenge,
                &hex::encode(other.sign_bytes(&auth_message(&challenge))),
            )
            .is_err());
    }
}
