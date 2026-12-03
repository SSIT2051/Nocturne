//! WebAssembly bindings for the Nocturne crypto core.
//!
//! Browsers cannot open raw TCP sockets, so a page cannot speak the tunnel
//! protocol directly. What it can do is everything that needs a key: derive an
//! address, sign a message, verify a relay's receipt before claiming it, and
//! check that a relay's advertised key matches its on-chain identity.
//!
//! The extension uses these exports to verify receipts locally and to show the
//! user which key their traffic is actually pinned to.

#![deny(unsafe_code)]

use nocturne_crypto::{Address, Identity, Receipt};
use wasm_bindgen::prelude::*;

fn to_js(error: impl std::fmt::Display) -> JsError {
    JsError::new(&error.to_string())
}

fn parse_public_key(value: &str) -> Result<[u8; 32], JsError> {
    let bytes = hex::decode(value).map_err(to_js)?;
    bytes
        .try_into()
        .map_err(|_| JsError::new("public key must be 32 bytes"))
}

/// An Ed25519 identity held in wasm memory.
#[wasm_bindgen]
pub struct KeyPair {
    identity: Identity,
}

#[wasm_bindgen]
impl KeyPair {
    /// Create a new random identity using the host CSPRNG.
    #[wasm_bindgen(constructor)]
    pub fn new() -> KeyPair {
        KeyPair {
            identity: Identity::generate(),
        }
    }

    /// Restore an identity from its 32 byte seed, hex encoded.
    pub fn from_seed(seed_hex: &str) -> Result<KeyPair, JsError> {
        let identity = Identity::from_hex(seed_hex).map_err(to_js)?;
        Ok(KeyPair { identity })
    }

    /// The account address, e.g. `noct1…`.
    pub fn address(&self) -> String {
        self.identity.address().to_string()
    }

    /// The Ed25519 public key, hex encoded.
    pub fn public_key(&self) -> String {
        hex::encode(self.identity.public_key())
    }

    /// The secret seed, hex encoded.
    ///
    /// Exported so the user can back up a browser identity. Never log it.
    pub fn seed(&self) -> String {
        self.identity.to_hex()
    }

    /// Sign an arbitrary message and return the signature as hex.
    pub fn sign(&self, message: &[u8]) -> String {
        hex::encode(self.identity.sign(message).to_bytes())
    }

    /// Verify a signature made by this identity.
    pub fn verify(&self, message: &[u8], signature_hex: &str) -> bool {
        let Ok(bytes) = hex::decode(signature_hex) else {
            return false;
        };
        let Ok(signature) = <[u8; 64]>::try_from(bytes) else {
            return false;
        };
        nocturne_crypto::identity::verify(&self.identity.public_key(), message, &signature).is_ok()
    }
}

impl Default for KeyPair {
    fn default() -> Self {
        Self::new()
    }
}

/// Verify a detached signature against a hex encoded public key.
#[wasm_bindgen]
pub fn verify(public_key_hex: &str, message: &[u8], signature_hex: &str) -> bool {
    let Ok(public_key) = parse_public_key(public_key_hex) else {
        return false;
    };
    let Ok(bytes) = hex::decode(signature_hex) else {
        return false;
    };
    let Ok(signature) = <[u8; 64]>::try_from(bytes) else {
        return false;
    };
    nocturne_crypto::identity::verify(&public_key, message, &signature).is_ok()
}

/// Derive an address from a hex encoded public key.
#[wasm_bindgen]
pub fn address_from_public_key(public_key_hex: &str) -> Result<String, JsError> {
    let public_key = parse_public_key(public_key_hex)?;
    Ok(Address::from_public_key(&public_key).to_string())
}

/// Check that an address really belongs to a public key.
#[wasm_bindgen]
pub fn address_matches_key(address: &str, public_key_hex: &str) -> bool {
    let Ok(public_key) = parse_public_key(public_key_hex) else {
        return false;
    };
    let Ok(parsed) = address.parse::<Address>() else {
        return false;
    };
    parsed == Address::from_public_key(&public_key)
}

/// Verify both signatures on a JSON encoded receipt.
#[wasm_bindgen]
pub fn verify_receipt(receipt_json: &str) -> Result<bool, JsError> {
    let receipt: Receipt = serde_json::from_str(receipt_json).map_err(to_js)?;
    Ok(receipt.validate().is_ok())
}

/// Summary of a receipt as JSON: amount, bytes, parties and epoch.
#[wasm_bindgen]
pub fn receipt_summary(receipt_json: &str) -> Result<String, JsError> {
    let receipt: Receipt = serde_json::from_str(receipt_json).map_err(to_js)?;
    let summary = serde_json::json!({
        "version": receipt.version,
        "relay": receipt.relay.to_string(),
        "client": receipt.client.to_string(),
        "epoch": receipt.epoch,
        "bytesUp": receipt.bytes_up.to_string(),
        "bytesDown": receipt.bytes_down.to_string(),
        "totalBytes": receipt.total_bytes().to_string(),
        "amount": receipt.amount().to_string(),
        "pricePerMb": receipt.price_per_mb.to_string(),
        "valid": receipt.validate().is_ok(),
    });
    serde_json::to_string(&summary).map_err(to_js)
}

/// The crate version, surfaced in the UI footer.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypair_signs_and_verifies() {
        let pair = KeyPair::new();
        let signature = pair.sign(b"hello nocturne");
        assert!(pair.verify(b"hello nocturne", &signature));
        assert!(!pair.verify(b"hello nocturn", &signature));
        assert!(verify(&pair.public_key(), b"hello nocturne", &signature));
    }

    #[test]
    fn address_roundtrip() {
        let pair = KeyPair::new();
        let address = address_from_public_key(&pair.public_key()).unwrap();
        assert_eq!(address, pair.address());
        assert!(address_matches_key(&address, &pair.public_key()));
        assert!(!address_matches_key(&address, &hex::encode([7u8; 32])));
    }

    #[test]
    fn seeds_restore_the_same_identity() {
        let pair = KeyPair::new();
        let restored = KeyPair::from_seed(&pair.seed()).unwrap();
        assert_eq!(pair.address(), restored.address());
    }
}
