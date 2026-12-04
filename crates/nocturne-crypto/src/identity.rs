//! Long term identities and X25519 static keys.
//!
//! A Nocturne node has two independent keys:
//!
//! * an **Ed25519 identity** that signs transactions, votes and relay receipts,
//!   and whose hash is the node's on-chain [`Address`];
//! * an **X25519 static key** that participates in the tunnel handshake.
//!
//! Keeping them separate means the key that is exposed to anonymous peers
//! (X25519) is not the key that authorises funds (Ed25519).

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use rand::RngCore;
use x25519_dalek::{PublicKey as XPublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::address::Address;
use crate::{CryptoError, Result, Signature};

/// An Ed25519 verifying key.
pub type PublicKey = [u8; 32];
/// An X25519 public key.
pub type StaticPublicKey = [u8; 32];

/// A node identity: an Ed25519 signing key plus a derived on-chain address.
#[derive(Clone, ZeroizeOnDrop)]
pub struct Identity {
    signing: SigningKey,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("address", &self.address())
            .finish_non_exhaustive()
    }
}

impl Identity {
    /// Generate a fresh identity from the operating system CSPRNG.
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut seed);
        let signing = SigningKey::from_bytes(&seed);
        seed.zeroize();
        Self { signing }
    }

    /// Restore an identity from its 32 byte seed.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(seed),
        }
    }

    /// Parse a 32 byte seed from a hex string.
    pub fn from_hex(hex_str: &str) -> Result<Self> {
        let raw = hex::decode(hex_str.trim()).map_err(|_| CryptoError::Encoding("identity hex"))?;
        let seed: [u8; 32] = raw
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("identity seed length"))?;
        Ok(Self::from_seed(&seed))
    }

    /// Export the secret seed. Treat the result as a secret.
    pub fn to_seed(&self) -> [u8; 32] {
        self.signing.to_bytes()
    }

    /// Export the secret seed as hex. Treat the result as a secret.
    pub fn to_hex(&self) -> String {
        hex::encode(self.to_seed())
    }

    /// The Ed25519 public key.
    pub fn public_key(&self) -> PublicKey {
        self.signing.verifying_key().to_bytes()
    }

    /// The on-chain address derived from the public key.
    pub fn address(&self) -> Address {
        Address::from_public_key(&self.public_key())
    }

    /// Sign a message.
    pub fn sign(&self, msg: &[u8]) -> Signature {
        self.signing.sign(msg)
    }

    /// Sign a message and return the raw 64 byte signature.
    pub fn sign_bytes(&self, msg: &[u8]) -> [u8; 64] {
        self.sign(msg).to_bytes()
    }
}

/// Verify an Ed25519 signature.
pub fn verify(public_key: &PublicKey, msg: &[u8], signature: &[u8; 64]) -> Result<()> {
    let vk =
        VerifyingKey::from_bytes(public_key).map_err(|_| CryptoError::InvalidKey("ed25519"))?;
    let sig = Signature::from_bytes(signature);
    vk.verify_strict(msg, &sig)
        .map_err(|_| CryptoError::BadSignature)
}

/// An X25519 static key used for tunnel handshakes.
#[derive(Clone, ZeroizeOnDrop)]
pub struct StaticKey {
    secret: StaticSecret,
    public: StaticPublicKey,
}

impl std::fmt::Debug for StaticKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StaticKey")
            .field("public", &hex::encode(self.public))
            .finish_non_exhaustive()
    }
}

impl StaticKey {
    /// Generate a fresh static key.
    pub fn generate() -> Self {
        let secret = StaticSecret::random();
        let public = XPublicKey::from(&secret).to_bytes();
        Self { secret, public }
    }

    /// Restore a static key from its 32 byte secret.
    pub fn from_bytes(secret: [u8; 32]) -> Self {
        let secret = StaticSecret::from(secret);
        let public = XPublicKey::from(&secret).to_bytes();
        Self { secret, public }
    }

    /// The public half.
    pub fn public_key(&self) -> StaticPublicKey {
        self.public
    }

    /// Raw secret bytes. Treat the result as a secret.
    pub fn to_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }

    /// Perform X25519 and reject non-contributory (low order) results.
    pub fn diffie_hellman(&self, peer: &StaticPublicKey) -> Result<[u8; 32]> {
        let shared = self.secret.diffie_hellman(&XPublicKey::from(*peer));
        if !shared.was_contributory() {
            return Err(CryptoError::InvalidKey("low order x25519 point"));
        }
        Ok(shared.to_bytes())
    }
}

/// Generate an ephemeral X25519 keypair, returned as `(secret, public)`.
///
/// The secret is plain bytes rather than a type so callers can zeroize it
/// immediately after use.
pub fn ephemeral_keypair() -> ([u8; 32], StaticPublicKey) {
    let secret = StaticSecret::random();
    let public = XPublicKey::from(&secret).to_bytes();
    (secret.to_bytes(), public)
}

/// Perform an ephemeral X25519 exchange.
pub fn ephemeral_dh(secret: &[u8; 32], peer: &StaticPublicKey) -> Result<[u8; 32]> {
    let secret = StaticSecret::from(*secret);
    let shared = secret.diffie_hellman(&XPublicKey::from(*peer));
    if !shared.was_contributory() {
        return Err(CryptoError::InvalidKey("low order x25519 point"));
    }
    Ok(shared.to_bytes())
}

/// Zeroize a byte buffer in place.
pub fn wipe(buf: &mut [u8]) {
    buf.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify() {
        let id = Identity::generate();
        let sig = id.sign_bytes(b"hello");
        verify(&id.public_key(), b"hello", &sig).unwrap();
        assert!(verify(&id.public_key(), b"hell0", &sig).is_err());
    }

    #[test]
    fn identity_roundtrips_through_hex() {
        let id = Identity::generate();
        let restored = Identity::from_hex(&id.to_hex()).unwrap();
        assert_eq!(id.public_key(), restored.public_key());
        assert_eq!(id.address(), restored.address());
    }

    #[test]
    fn distinct_identities_have_distinct_addresses() {
        assert_ne!(
            Identity::generate().address(),
            Identity::generate().address()
        );
    }

    #[test]
    fn x25519_agreement_is_symmetric() {
        let a = StaticKey::generate();
        let b = StaticKey::generate();
        assert_eq!(
            a.diffie_hellman(&b.public_key()).unwrap(),
            b.diffie_hellman(&a.public_key()).unwrap()
        );
    }

    #[test]
    fn ephemeral_agreement_matches_static_api() {
        let (eph_secret, eph_public) = ephemeral_keypair();
        let peer = StaticKey::generate();
        let from_eph = ephemeral_dh(&eph_secret, &peer.public_key()).unwrap();
        let from_peer = peer.diffie_hellman(&eph_public).unwrap();
        assert_eq!(from_eph, from_peer);
    }

    #[test]
    fn low_order_point_is_rejected() {
        let key = StaticKey::generate();
        assert!(key.diffie_hellman(&[0u8; 32]).is_err());
    }
}
