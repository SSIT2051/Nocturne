//! Serde adapter for 64 byte arrays (signatures).
//!
//! `serde` implements arrays only up to 32 elements, so fixed size signatures
//! need an explicit implementation. The encoding is a 64 element tuple, which
//! `bincode` writes as 64 raw bytes.

use serde::de::{Error, SeqAccess, Visitor};
use serde::ser::SerializeTuple;
use serde::{Deserializer, Serializer};
use std::fmt;

/// Serialize a `[u8; 64]` as a fixed 64 element sequence.
pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
    let mut t = s.serialize_tuple(64)?;
    for byte in v {
        t.serialize_element(byte)?;
    }
    t.end()
}

/// Deserialize a `[u8; 64]` from a fixed 64 element sequence.
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 64], D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = [u8; 64];
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a 64 byte signature")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = [0u8; 64];
            for slot in out.iter_mut() {
                *slot = seq
                    .next_element()?
                    .ok_or_else(|| A::Error::custom("short signature"))?;
            }
            Ok(out)
        }
    }
    d.deserialize_tuple(64, V)
}
