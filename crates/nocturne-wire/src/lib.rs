//! Nocturne tunnel wire protocol.
//!
//! # Threat model
//!
//! The relay is untrusted. It must not be able to read or modify tunnel
//! traffic, and it must not be able to impersonate a relay the client intended
//! to reach. The client pins two values out of band (from the chain registry):
//! the relay's X25519 static key and its Ed25519 identity key. Both are
//! required, which means an active attacker needs to break X25519 *and*
//! Ed25519 to impersonate a relay.
//!
//! # Handshake
//!
//! One round trip, three Diffie-Hellman operations:
//!
//! ```text
//! client                                  relay
//!   |  ClientHello (e_i, s_i, id_i, ts, sig)  |
//!   |----------------------------------------->|
//!   |                                          |  verify sig_i, ts window, replay
//!   |  ServerHello (e_r, id_r, confirm, sig_r) |
//!   |<-----------------------------------------|
//!   |  verify confirm, verify sig_r vs pinned  |
//! ```
//!
//! Shared secrets, all folded into HKDF:
//!
//! * `dh1 = X25519(e_i, S_r)` — ties the session to the pinned relay key.
//! * `dh2 = X25519(e_r, S_i)` — ties the session to the client static key.
//! * `dh3 = X25519(e_i, e_r)` — forward secrecy for the session keys.
//!
//! `confirm` is a tag over the transcript under the derived master key, so the
//! client only accepts a relay that actually completed the key exchange.
//!
//! # Frames
//!
//! After the handshake the connection carries length-prefixed AEAD frames with
//! a strict per-direction counter. Because the transport is an ordered stream,
//! any reordering, truncation or replay is rejected rather than resynchronised.

#![deny(unsafe_code)]

pub mod frame;
pub mod handshake;
pub mod replay;
pub mod stream;

pub use frame::{FrameCodec, MAX_PAYLOAD};
pub use handshake::{
    accept_hello, ClientConfig, ClientHandshake, HandshakeError, ServerConfig, Session,
};
pub use replay::ReplayCache;
pub use stream::SecureStream;
