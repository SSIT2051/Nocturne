//! Signing in with a phrase, and acting as the account it derives.
//!
//! There is no account database. A phrase is stretched with Argon2id into a
//! key, the key names an address, and a short lived bearer token lets the local
//! UI act as that address without ever holding the private key itself. The
//! token is only minted by the node, only handed to a caller on loopback, and
//! only because the node already trusts the loopback caller with the keys.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nocturne_crypto::Identity;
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
}

struct Entry {
    identity: Identity,
    expires_at: u64,
}

/// Issued bearer tokens.
#[derive(Default)]
pub struct Sessions {
    inner: Mutex<BTreeMap<String, Entry>>,
    /// Unlock attempts inside the current window, oldest first.
    attempts: Mutex<std::collections::VecDeque<std::time::Instant>>,
}

/// Attempts allowed per window. A passphrase is only as strong as the number
/// of guesses it survives, and nothing else throttles `/v1/auth/unlock`.
const UNLOCK_WINDOW: Duration = Duration::from_secs(60);
const UNLOCK_ATTEMPTS: usize = 10;

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions").finish_non_exhaustive()
    }
}

impl Sessions {
    /// Derive the identity for `phrase` and mint a token for it.
    pub fn unlock(&self, phrase: &str, account: &str) -> Result<(String, Session), String> {
        {
            let mut attempts = self.attempts.lock().expect("attempt lock");
            while attempts
                .front()
                .is_some_and(|at| at.elapsed() > UNLOCK_WINDOW)
            {
                attempts.pop_front();
            }
            if attempts.len() >= UNLOCK_ATTEMPTS {
                return Err("too many unlock attempts, wait a minute".into());
            }
            attempts.push_back(std::time::Instant::now());
        }
        let identity =
            nocturne_crypto::identity_from_phrase(phrase, account).map_err(|e| e.to_string())?;
        let expires_at = now() + SESSION_TTL_SECS;
        let token = self.new_token(&identity, expires_at);
        let session = Session {
            address: identity.address().to_string(),
            expires_at,
        };
        Ok((token, session))
    }

    fn new_token(&self, identity: &Identity, expires_at: u64) -> String {
        let mut nonce = [0u8; 32];
        getrandom_fill(&mut nonce);
        let token = hex::encode(&nonce[..24]);
        let mut inner = self.inner.lock().expect("session lock");
        inner.retain(|_, entry| entry.expires_at > now());
        inner.insert(
            token.clone(),
            Entry {
                identity: identity.clone(),
                expires_at,
            },
        );
        token
    }

    /// The identity behind `token`, if the token is still valid.
    pub fn identity(&self, token: &str) -> Option<Identity> {
        let mut inner = self.inner.lock().expect("session lock");
        inner.retain(|_, entry| entry.expires_at > now());
        inner.get(token).map(|entry| entry.identity.clone())
    }

    /// Whether `token` may be presented by the peer whose static key is `peer`.
    ///
    /// A token is minted for the identity that unlocked it, so the address
    /// derived from the peer's key must match the session's.
    pub fn verify_for(&self, token: &str, peer: [u8; 32]) -> bool {
        let mut inner = self.inner.lock().expect("session lock");
        inner.retain(|_, entry| entry.expires_at > now());
        let expected = nocturne_crypto::Address::from_public_key(&peer);
        inner
            .get(token)
            .is_some_and(|entry| entry.identity.address() == expected)
    }

    /// The session description behind `token`.
    pub fn describe(&self, token: &str) -> Option<Session> {
        let inner = self.inner.lock().expect("session lock");
        inner.get(token).map(|entry| Session {
            address: entry.identity.address().to_string(),
            expires_at: entry.expires_at,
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
    fn bound_token_is_refused_for_another_identity() {
        let sessions = Sessions::default();
        let (token, _) = sessions.unlock("phrase one two three", "client").expect("unlock");
        let other = nocturne_crypto::Identity::generate();
        assert!(!sessions.verify_for(&token, other.public_key()));
    }

    #[test]
    fn bound_token_is_accepted_for_its_owner() {
        let sessions = Sessions::default();
        let (token, session) = sessions.unlock("phrase one two three", "client").expect("unlock");
        let identity = nocturne_crypto::identity_from_phrase("phrase one two three", "client").unwrap();
        assert_eq!(identity.address().to_string(), session.address);
        assert!(sessions.verify_for(&token, identity.public_key()));
    }

    #[test]
    fn unlock_is_rate_limited() {
        let sessions = Sessions::default();
        for i in 0..UNLOCK_ATTEMPTS {
            assert!(
                sessions.unlock("correct horse battery staple", "browse").is_ok(),
                "attempt {i} should be allowed"
            );
        }
        let refused = sessions.unlock("correct horse battery staple", "browse");
        assert!(refused.is_err(), "the attempt after the window limit must fail");
        assert!(refused.unwrap_err().starts_with("too many"));
    }

    #[test]
    fn unlock_returns_a_working_token() {
        let sessions = Sessions::default();
        let (token, session) = sessions
            .unlock("correct horse battery staple", "browse")
            .unwrap();
        assert_eq!(session.address, sessions.identity(&token).unwrap().address().to_string());
        assert!(sessions.revoke(&token));
        assert!(sessions.identity(&token).is_none());
    }

    #[test]
    fn a_short_phrase_is_refused() {
        let sessions = Sessions::default();
        assert!(sessions.unlock("abc", "browse").is_err());
    }
}
