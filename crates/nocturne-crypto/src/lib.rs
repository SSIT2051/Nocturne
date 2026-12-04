//! Cryptographic building blocks for Nocturne.
//!
//! The crate deliberately exposes a small, auditable surface:
//!
//! * [`hash`] — domain-separated BLAKE3 hashing and Merkle roots.
//! * [`aead`] — ChaCha20-Poly1305 with a counter-derived nonce scheme.
//! * [`kdf`] — HKDF-SHA256 helpers.
//! * [`identity`] — Ed25519 identities and X25519 static keys.
//! * [`address`] — human readable, checksummed account addresses.
//! * [`phrase`] — passphrase to identity, so login needs no server.
//!
//! Every primitive here is provided by a well reviewed implementation
//! (`RustCrypto` / `dalek`). This crate only composes them, and composition is
//! where mistakes happen, so each composition has a test that pins its
//! behaviour.

#![deny(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod address;
pub mod aead;
pub mod hash;
pub mod identity;
pub mod kdf;
pub mod phrase;
pub mod receipt;
pub mod serde64;
pub mod voucher;

pub use address::{Address, ADDRESS_LEN};
pub use aead::{Nonce, KEY_LEN, NONCE_LEN, TAG_LEN};
pub use hash::{hash, hash_domain, merkle_root, Hash};
pub use identity::{Identity, PublicKey, StaticKey, StaticPublicKey};
pub use phrase::{identity_from_phrase, seed_from_phrase, static_key_from_phrase, PhraseError};
pub use receipt::Receipt;
pub use voucher::{expected_amount, PaymentVoucher, VoucherAck, VOUCHER_VERSION};

/// Re-exported for callers that need the raw signature type.
pub use ed25519_dalek::Signature;

/// Common result type used across the crate.
pub type Result<T, E = CryptoError> = std::result::Result<T, E>;

/// Errors produced by the cryptographic layer.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("invalid key material: {0}")]
    InvalidKey(&'static str),
    #[error("signature verification failed")]
    BadSignature,
    #[error("authentication failed")]
    AuthFailed,
    #[error("invalid encoding: {0}")]
    Encoding(&'static str),
}
