//! Human readable account addresses.
//!
//! An address is the first 20 bytes of a domain separated BLAKE3 hash of an
//! Ed25519 public key, rendered as `noct1` + lowercase base32 with a 4 byte
//! checksum. The checksum exists so that a typo is rejected at parse time
//! instead of silently sending funds to a random account.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::hash::hash_domain;
use crate::CryptoError;

/// Length of the raw address payload in bytes.
pub const ADDRESS_LEN: usize = 20;

const HRP: &str = "noct1";
const CHECKSUM_LEN: usize = 4;
const B32_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// A 20 byte account address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Address(pub [u8; ADDRESS_LEN]);

impl Address {
    /// The all-zero address. Used as a burn sink and as a placeholder.
    pub const ZERO: Address = Address([0u8; ADDRESS_LEN]);

    /// Derive the address for an Ed25519 public key.
    pub fn from_public_key(public_key: &[u8; 32]) -> Self {
        let digest = hash_domain("nocturne/address", public_key);
        let mut out = [0u8; ADDRESS_LEN];
        out.copy_from_slice(&digest[..ADDRESS_LEN]);
        Address(out)
    }

    /// Wrap raw bytes.
    pub fn from_bytes(bytes: [u8; ADDRESS_LEN]) -> Self {
        Address(bytes)
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8; ADDRESS_LEN] {
        &self.0
    }

    fn checksum(&self) -> [u8; CHECKSUM_LEN] {
        let digest = hash_domain("nocturne/address-checksum", &self.0);
        let mut out = [0u8; CHECKSUM_LEN];
        out.copy_from_slice(&digest[..CHECKSUM_LEN]);
        out
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut payload = Vec::with_capacity(ADDRESS_LEN + CHECKSUM_LEN);
        payload.extend_from_slice(&self.0);
        payload.extend_from_slice(&self.checksum());
        f.write_str(HRP)?;
        f.write_str(&base32_encode(&payload))
    }
}

impl std::str::FromStr for Address {
    type Err = CryptoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let body = s
            .strip_prefix(HRP)
            .ok_or(CryptoError::Encoding("address prefix"))?;
        let raw = base32_decode(body)?;
        if raw.len() != ADDRESS_LEN + CHECKSUM_LEN {
            return Err(CryptoError::Encoding("address length"));
        }
        let mut bytes = [0u8; ADDRESS_LEN];
        bytes.copy_from_slice(&raw[..ADDRESS_LEN]);
        let addr = Address(bytes);
        if raw[ADDRESS_LEN..] != addr.checksum() {
            return Err(CryptoError::Encoding("address checksum"));
        }
        Ok(addr)
    }
}

impl Serialize for Address {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Address {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

fn base32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32_ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
            buffer &= (1 << bits) - 1;
        }
    }
    if bits > 0 {
        out.push(B32_ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

fn base32_decode(input: &str) -> Result<Vec<u8>, CryptoError> {
    let mut out = Vec::with_capacity(input.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for c in input.chars() {
        let value = match c {
            'a'..='z' => c as u32 - 'a' as u32,
            '2'..='7' => c as u32 - '2' as u32 + 26,
            _ => return Err(CryptoError::Encoding("base32 alphabet")),
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    if bits >= 5 || buffer != 0 {
        return Err(CryptoError::Encoding("base32 padding"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let addr = Address::from_public_key(&[3u8; 32]);
        let text = addr.to_string();
        assert!(text.starts_with("noct1"));
        assert_eq!(text.parse::<Address>().unwrap(), addr);
    }

    #[test]
    fn derivation_is_deterministic_and_distinct() {
        assert_eq!(
            Address::from_public_key(&[1u8; 32]),
            Address::from_public_key(&[1u8; 32])
        );
        assert_ne!(
            Address::from_public_key(&[1u8; 32]),
            Address::from_public_key(&[2u8; 32])
        );
    }

    #[test]
    fn checksum_rejects_typos() {
        let addr = Address::from_public_key(&[9u8; 32]);
        let mut text = addr.to_string();
        let last = text.pop().unwrap();
        let swapped = if last == 'a' { 'b' } else { 'a' };
        text.push(swapped);
        assert!(text.parse::<Address>().is_err());
    }

    #[test]
    fn wrong_prefix_is_rejected() {
        let addr = Address::from_public_key(&[9u8; 32]);
        let text = addr.to_string().replace("noct1", "nox1");
        assert!(text.parse::<Address>().is_err());
    }

    #[test]
    fn uppercase_is_rejected() {
        let addr = Address::from_public_key(&[4u8; 32]);
        assert!(addr.to_string().to_uppercase().parse::<Address>().is_err());
    }

    #[test]
    fn json_roundtrip() {
        let addr = Address::from_public_key(&[5u8; 32]);
        let json = serde_json::to_string(&addr).unwrap();
        let back: Address = serde_json::from_str(&json).unwrap();
        assert_eq!(addr, back);
    }
}
