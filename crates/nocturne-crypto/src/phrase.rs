//! Turning a passphrase into an identity.
//!
//! This is the "log in with a phrase" path: no server, no account record, no
//! email. The same phrase and account name always derive the same signing key,
//! so restoring on another device needs nothing but the words the user already
//! remembers.
//!
//! Argon2id is deliberately slow and memory hungry, which is what makes a
//! memorable phrase expensive to guess. The cost parameters here are the
//! OWASP baseline (64 MiB, 3 passes, 1 lane).

use argon2::{Algorithm, Argon2, Params, Version};
use thiserror::Error;
use zeroize::Zeroize;

use crate::hash::hash_domain;
use crate::identity::{Identity, StaticKey};

/// Domain separator, so a phrase used here cannot collide with another app.
pub const PHRASE_CONTEXT: &str = "nocturne.identity.v1";
/// Encoded bytes, matching the seed size of an Ed25519 identity.
pub const PHRASE_SEED_LEN: usize = 32;
/// Shortest phrase accepted. Longer is strictly better.
pub const MIN_PHRASE_CHARS: usize = 12;

/// Why a phrase could not be turned into an identity.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PhraseError {
    /// The phrase is too short to be worth deriving from.
    #[error("phrase must be at least {MIN_PHRASE_CHARS} characters")]
    TooShort,
    /// Passphrase KDF rejected the cost parameters.
    #[error("passphrase derivation failed")]
    Derive,
}

/// Collapse whitespace and case so "Red  Fox " and "red fox" agree.
pub fn normalise(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Derive the 32 byte identity seed for `phrase` and `account`.
///
/// `account` separates identities that share a phrase, which is what lets one
/// person run a browsing key and a relay key from the same recovery words.
pub fn seed_from_phrase(phrase: &str, account: &str) -> Result<[u8; PHRASE_SEED_LEN], PhraseError> {
    let phrase = normalise(phrase);
    if phrase.chars().count() < MIN_PHRASE_CHARS {
        return Err(PhraseError::TooShort);
    }
    let account = normalise(account);
    let salt = format!("{PHRASE_CONTEXT}|{account}");

    let params =
        Params::new(64 * 1024, 3, 1, Some(PHRASE_SEED_LEN)).map_err(|_| PhraseError::Derive)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut seed = [0u8; PHRASE_SEED_LEN];
    argon
        .hash_password_into(phrase.as_bytes(), salt.as_bytes(), &mut seed)
        .map_err(|_| PhraseError::Derive)?;
    Ok(seed)
}

/// Derive a full identity from a phrase.
pub fn identity_from_phrase(phrase: &str, account: &str) -> Result<Identity, PhraseError> {
    let mut seed = seed_from_phrase(phrase, account)?;
    let identity = Identity::from_seed(&seed);
    seed.zeroize();
    Ok(identity)
}

/// Derive the X25519 static key that belongs with the phrase identity.
///
/// A restore has to bring back both keys, otherwise a device that logs in with
/// the same words would present a different static key to relays.
pub fn static_key_from_phrase(phrase: &str, account: &str) -> Result<StaticKey, PhraseError> {
    let mut seed = seed_from_phrase(phrase, account)?;
    let derived = hash_domain("nocturne/static-key", &seed);
    seed.zeroize();
    Ok(StaticKey::from_bytes(derived))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_phrase_always_gives_the_same_address() {
        let a = identity_from_phrase("correct horse battery staple", "browse").unwrap();
        let b = identity_from_phrase("  Correct   Horse Battery Staple ", "BROWSE").unwrap();
        assert_eq!(a.address(), b.address());
    }

    #[test]
    fn accounts_and_phrases_separate_identities() {
        let base = identity_from_phrase("correct horse battery staple", "browse").unwrap();
        let other_account = identity_from_phrase("correct horse battery staple", "relay").unwrap();
        let other_phrase = identity_from_phrase("correct horse battery staple!", "browse").unwrap();
        assert_ne!(base.address(), other_account.address());
        assert_ne!(base.address(), other_phrase.address());
    }

    #[test]
    fn the_static_key_is_reproducible_too() {
        let a = static_key_from_phrase("correct horse battery staple", "browse").unwrap();
        let b = static_key_from_phrase("correct horse battery staple", "browse").unwrap();
        assert_eq!(a.public_key(), b.public_key());
    }

    #[test]
    fn short_phrases_are_refused() {
        assert_eq!(
            seed_from_phrase("short", "browse").unwrap_err(),
            PhraseError::TooShort
        );
    }
}
