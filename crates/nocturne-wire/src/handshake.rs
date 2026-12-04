//! One round trip authenticated key exchange.

use std::time::{SystemTime, UNIX_EPOCH};

use nocturne_crypto::address::Address;
use nocturne_crypto::hash::hash_parts;
use nocturne_crypto::identity::{ephemeral_dh, ephemeral_keypair};
use nocturne_crypto::{aead, kdf, Identity, StaticKey, StaticPublicKey};
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::frame::FrameCodec;
use crate::replay::ReplayCache;

/// Serde helpers for fixed 64 byte signatures, which `serde` does not
/// implement natively.
mod sig64 {
    use serde::de::{Error, SeqAccess, Visitor};
    use serde::ser::SerializeTuple;
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer>(v: &[u8; 64], s: S) -> Result<S::Ok, S::Error> {
        let mut t = s.serialize_tuple(64)?;
        for byte in v {
            t.serialize_element(byte)?;
        }
        t.end()
    }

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
}

/// Protocol version carried in every handshake message.
pub const VERSION: u16 = 1;
/// Hard cap on a handshake message, used before any key exists.
pub const MAX_HANDSHAKE_MSG: usize = 1024;
/// How far a client timestamp may drift from the relay clock.
pub const TIMESTAMP_WINDOW_SECS: u64 = 300;

const CONFIRM_DIRECTION: u8 = 0xFF;
const HANDSHAKE_INFO: &[u8] = b"nocturne/v1/handshake";
const SESSION_INFO: &[u8] = b"nocturne/v1/session";

/// Errors produced while establishing a session.
#[derive(Debug, thiserror::Error)]
pub enum HandshakeError {
    #[error("handshake message exceeds {MAX_HANDSHAKE_MSG} bytes")]
    TooLarge,
    #[error("unsupported protocol version {0}")]
    Version(u16),
    #[error("handshake timestamp is outside the allowed window")]
    Timestamp,
    #[error("handshake nonce was already used")]
    Replay,
    #[error("client signature is invalid")]
    ClientSignature,
    #[error("relay signature is invalid")]
    RelaySignature,
    #[error("relay identity does not match the pinned identity")]
    IdentityMismatch,
    #[error("key confirmation failed")]
    Confirm,
    #[error("key exchange failed: {0}")]
    KeyExchange(#[from] nocturne_crypto::CryptoError),
    #[error("malformed handshake message")]
    Malformed,
    #[error("transport error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<bincode::Error> for HandshakeError {
    fn from(_: bincode::Error) -> Self {
        HandshakeError::Malformed
    }
}

/// The client's first message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientHello {
    /// Protocol version.
    pub version: u16,
    /// Ephemeral X25519 public key.
    pub ephemeral: [u8; 32],
    /// Client long term X25519 static public key.
    pub static_key: [u8; 32],
    /// Client Ed25519 identity public key.
    pub identity: [u8; 32],
    /// Unix seconds, used for a coarse freshness check.
    pub timestamp: u64,
    /// Random nonce, remembered by the relay to reject replays.
    pub nonce: [u8; 16],
    /// Ed25519 signature over [`ClientHello::signing_message`].
    #[serde(with = "sig64")]
    pub signature: [u8; 64],
}

impl ClientHello {
    /// The message the client signs.
    ///
    /// It binds the hello to the relay's static key, so a hello captured for
    /// relay A cannot be replayed at relay B.
    pub fn signing_message(&self, relay_static: &StaticPublicKey) -> [u8; 32] {
        let version = self.version.to_le_bytes();
        let timestamp = self.timestamp.to_le_bytes();
        hash_parts(
            "nocturne/handshake/hello",
            &[
                &version,
                &self.ephemeral,
                &self.static_key,
                &self.identity,
                &timestamp,
                &self.nonce,
                relay_static,
            ],
        )
    }
}

/// The relay's reply.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerHello {
    /// Protocol version.
    pub version: u16,
    /// Ephemeral X25519 public key.
    pub ephemeral: [u8; 32],
    /// Relay Ed25519 identity public key.
    pub identity: [u8; 32],
    /// Key confirmation tag over the transcript.
    pub confirm: [u8; 16],
    /// Ed25519 signature over [`ServerHello::signing_message`].
    #[serde(with = "sig64")]
    pub signature: [u8; 64],
}

impl ServerHello {
    /// The message the relay signs. It covers the transcript, so the signature
    /// is bound to this exact client hello.
    pub fn signing_message(&self, transcript: &[u8; 32]) -> [u8; 32] {
        let version = self.version.to_le_bytes();
        hash_parts(
            "nocturne/handshake/server-sig",
            &[
                &version,
                &self.ephemeral,
                &self.identity,
                &self.confirm,
                transcript,
            ],
        )
    }
}

/// Client side handshake configuration.
pub struct ClientConfig {
    /// Client identity, used to sign the hello.
    pub identity: Identity,
    /// Client X25519 static key.
    pub static_key: StaticKey,
    /// Pinned relay X25519 static key.
    pub relay_static: StaticPublicKey,
    /// Pinned relay Ed25519 identity.
    pub relay_identity: [u8; 32],
}

impl std::fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientConfig")
            .field("relay_static", &hex::encode(self.relay_static))
            .field("relay_identity", &hex::encode(self.relay_identity))
            .finish_non_exhaustive()
    }
}

/// Relay side handshake configuration.
pub struct ServerConfig {
    /// Relay identity, used to sign the reply.
    pub identity: Identity,
    /// Relay X25519 static key.
    pub static_key: StaticKey,
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("address", &self.identity.address())
            .finish_non_exhaustive()
    }
}

/// A completed session.
#[derive(Debug, Clone)]
pub struct Session {
    /// Random session identifier, useful for receipts and logs.
    pub session_id: [u8; 16],
    /// Peer Ed25519 identity.
    pub peer_identity: [u8; 32],
    /// Peer on-chain address.
    pub peer_address: Address,
    send_key: [u8; 32],
    recv_key: [u8; 32],
}

impl Session {
    /// Consume the session into a frame codec.
    pub fn into_codec(self) -> FrameCodec {
        FrameCodec::new(self.send_key, self.recv_key)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.send_key.zeroize();
        self.recv_key.zeroize();
    }
}

/// In-progress client handshake.
pub struct ClientHandshake {
    config: ClientConfig,
    ephemeral_secret: [u8; 32],
    hello_bytes: Vec<u8>,
}

impl std::fmt::Debug for ClientHandshake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientHandshake")
            .field("relay_identity", &hex::encode(self.config.relay_identity))
            .finish_non_exhaustive()
    }
}

impl Drop for ClientHandshake {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.ephemeral_secret.zeroize();
    }
}

/// Current unix time in seconds.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl ClientHandshake {
    /// Build a hello for `config`, stamping the current time.
    pub fn start(config: ClientConfig) -> (Self, Vec<u8>) {
        Self::start_at(config, unix_now())
    }

    /// Build a hello with an explicit timestamp.
    pub fn start_at(config: ClientConfig, now: u64) -> (Self, Vec<u8>) {
        let (ephemeral_secret, ephemeral) = ephemeral_keypair();
        let mut nonce = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut nonce);
        let mut hello = ClientHello {
            version: VERSION,
            ephemeral,
            static_key: config.static_key.public_key(),
            identity: config.identity.public_key(),
            timestamp: now,
            nonce,
            signature: [0u8; 64],
        };
        let msg = hello.signing_message(&config.relay_static);
        hello.signature = config.identity.sign_bytes(&msg);
        let hello_bytes = bincode::serialize(&hello).expect("serializable hello");
        (
            Self {
                config,
                ephemeral_secret,
                hello_bytes: hello_bytes.clone(),
            },
            hello_bytes,
        )
    }

    /// The hello bytes that must be sent to the relay.
    pub fn hello_bytes(&self) -> &[u8] {
        &self.hello_bytes
    }

    /// Verify the relay reply and derive the session.
    pub fn finish(self, server_hello_bytes: &[u8]) -> Result<Session, HandshakeError> {
        if server_hello_bytes.len() > MAX_HANDSHAKE_MSG {
            return Err(HandshakeError::TooLarge);
        }
        let server: ServerHello = bincode::deserialize(server_hello_bytes)?;
        if server.version != VERSION {
            return Err(HandshakeError::Version(server.version));
        }
        if server.identity != self.config.relay_identity {
            return Err(HandshakeError::IdentityMismatch);
        }

        let transcript = transcript_hash(&self.hello_bytes, &server);
        let (master, send_key, recv_key) = derive_session(
            &transcript,
            &self.ephemeral_secret,
            &self.config.static_key,
            &self.config.relay_static,
            &server.ephemeral,
            Role::Client,
        )?;

        let confirm = aead::open(
            &master,
            &aead::nonce(0, CONFIRM_DIRECTION),
            &transcript,
            &server.confirm,
        )
        .map_err(|_| HandshakeError::Confirm)?;
        if !confirm.is_empty() {
            return Err(HandshakeError::Confirm);
        }

        nocturne_crypto::identity::verify(
            &server.identity,
            &server.signing_message(&transcript),
            &server.signature,
        )
        .map_err(|_| HandshakeError::RelaySignature)?;

        Ok(Session {
            session_id: session_id(&master, &transcript),
            peer_identity: server.identity,
            peer_address: Address::from_public_key(&server.identity),
            send_key,
            recv_key,
        })
    }
}

/// Accept a client hello and produce the relay's reply plus session.
pub fn accept_hello(
    hello_bytes: &[u8],
    config: &ServerConfig,
    replay: &mut ReplayCache,
    now: u64,
) -> Result<(Vec<u8>, Session), HandshakeError> {
    if hello_bytes.len() > MAX_HANDSHAKE_MSG {
        return Err(HandshakeError::TooLarge);
    }
    let hello: ClientHello = bincode::deserialize(hello_bytes)?;
    if hello.version != VERSION {
        return Err(HandshakeError::Version(hello.version));
    }
    if now.abs_diff(hello.timestamp) > TIMESTAMP_WINDOW_SECS {
        return Err(HandshakeError::Timestamp);
    }
    nocturne_crypto::identity::verify(
        &hello.identity,
        &hello.signing_message(&config.static_key.public_key()),
        &hello.signature,
    )
    .map_err(|_| HandshakeError::ClientSignature)?;
    if !replay.check_and_insert(hello.nonce, now) {
        return Err(HandshakeError::Replay);
    }

    let (server_ephemeral_secret, server_ephemeral) = ephemeral_keypair();
    let mut server = ServerHello {
        version: VERSION,
        ephemeral: server_ephemeral,
        identity: config.identity.public_key(),
        confirm: [0u8; 16],
        signature: [0u8; 64],
    };
    let transcript = transcript_hash(hello_bytes, &server);
    let (master, send_key, recv_key) = derive_session(
        &transcript,
        &server_ephemeral_secret,
        &config.static_key,
        &hello.static_key,
        &hello.ephemeral,
        Role::Server,
    )?;

    let confirm = aead::seal(
        &master,
        &aead::nonce(0, CONFIRM_DIRECTION),
        &transcript,
        &[],
    )?;
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&confirm);
    server.confirm = tag;
    server.signature = config
        .identity
        .sign_bytes(&server.signing_message(&transcript));

    let reply = bincode::serialize(&server).expect("serializable server hello");
    Ok((
        reply,
        Session {
            session_id: session_id(&master, &transcript),
            peer_identity: hello.identity,
            peer_address: Address::from_public_key(&hello.identity),
            send_key,
            recv_key,
        },
    ))
}

#[derive(Clone, Copy)]
enum Role {
    Client,
    Server,
}

fn transcript_hash(hello_bytes: &[u8], server: &ServerHello) -> [u8; 32] {
    let version = server.version.to_le_bytes();
    hash_parts(
        "nocturne/handshake/transcript",
        &[hello_bytes, &version, &server.ephemeral, &server.identity],
    )
}

/// Derive the master key and both directional keys.
///
/// The two DH operations that involve a static key are mirrored between the
/// roles, which is why `role` selects the argument order:
///
/// * `dh1 = X25519(e_i, S_r)` — client: own eph vs peer static; server: own static vs peer eph.
/// * `dh2 = X25519(e_r, S_i)` — client: own static vs peer eph; server: own eph vs peer static.
/// * `dh3 = X25519(e_i, e_r)` — symmetric.
// Send key, receive key and channel binding, in that order.
type SessionKeys = ([u8; 32], [u8; 32], [u8; 32]);

fn derive_session(
    transcript: &[u8; 32],
    own_ephemeral: &[u8; 32],
    own_static: &StaticKey,
    peer_static: &[u8; 32],
    peer_ephemeral: &[u8; 32],
    role: Role,
) -> Result<SessionKeys, HandshakeError> {
    let (dh1, dh2) = match role {
        Role::Client => (
            ephemeral_dh(own_ephemeral, peer_static)?,
            own_static.diffie_hellman(peer_ephemeral)?,
        ),
        Role::Server => (
            own_static.diffie_hellman(peer_ephemeral)?,
            ephemeral_dh(own_ephemeral, peer_static)?,
        ),
    };
    let dh3 = ephemeral_dh(own_ephemeral, peer_ephemeral)?;

    let mut ikm = [0u8; 96];
    ikm[..32].copy_from_slice(&dh1);
    ikm[32..64].copy_from_slice(&dh2);
    ikm[64..].copy_from_slice(&dh3);

    let master_bytes = kdf::hkdf(transcript, &ikm, HANDSHAKE_INFO, 32);
    let mut master = [0u8; 32];
    master.copy_from_slice(&master_bytes);

    let stream = kdf::hkdf(&master, transcript, SESSION_INFO, 64);
    let (c2s, s2c) = kdf::split_key(&stream);
    let (send_key, recv_key) = match role {
        Role::Client => (c2s, s2c),
        Role::Server => (s2c, c2s),
    };
    Ok((master, send_key, recv_key))
}

fn session_id(master: &[u8; 32], transcript: &[u8; 32]) -> [u8; 16] {
    let digest = hash_parts("nocturne/session-id", &[master, transcript]);
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Party {
        identity: Identity,
        static_key: StaticKey,
    }

    fn party() -> Party {
        Party {
            identity: Identity::generate(),
            static_key: StaticKey::generate(),
        }
    }

    fn handshake() -> (Session, Session, Party, Party) {
        let client = party();
        let relay = party();
        let (ch, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        let (reply, server_session) = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        )
        .expect("server accepts");
        let client_session = ch.finish(&reply).expect("client finishes");
        (client_session, server_session, client, relay)
    }

    #[test]
    fn sessions_agree_on_keys_and_identity() {
        let (client, server, _c, relay) = handshake();
        assert_eq!(client.session_id, server.session_id);
        assert_eq!(client.peer_identity, relay.identity.public_key());
        assert_eq!(server.peer_identity, _c.identity.public_key());
        assert_eq!(client.peer_address, relay.identity.address());
    }

    #[test]
    fn derived_codecs_can_talk() {
        let (client, server, _, _) = handshake();
        let mut c = client.into_codec();
        let mut s = server.into_codec();
        let f = c.seal(b"ping").unwrap();
        assert_eq!(s.open(&f).unwrap(), b"ping");
        let f = s.seal(b"pong").unwrap();
        assert_eq!(c.open(&f).unwrap(), b"pong");
    }

    #[test]
    fn client_rejects_wrong_pinned_identity() {
        let client = party();
        let relay = party();
        let impostor = party();
        let (ch, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: impostor.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        let (reply, _) = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        )
        .unwrap();
        assert!(matches!(
            ch.finish(&reply),
            Err(HandshakeError::IdentityMismatch)
        ));
    }

    #[test]
    fn pinning_the_wrong_static_key_is_caught_at_the_relay() {
        let client = party();
        let relay = party();
        let other = party();
        let (ch, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: other.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        // The hello is signed over the pinned (wrong) static key, so the real
        // relay rejects it outright: the client cannot be tricked into a
        // session with a key it did not pin.
        let result = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        );
        assert!(matches!(result, Err(HandshakeError::ClientSignature)));
        let _ = ch;
    }

    #[test]
    fn server_rejects_tampered_hello() {
        let client = party();
        let relay = party();
        let (_, mut hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let last = hello.len() - 1;
        hello[last] ^= 1;
        let mut replay = ReplayCache::new(600);
        let result = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        );
        assert!(result.is_err());
    }

    #[test]
    fn server_rejects_stale_timestamp() {
        let client = party();
        let relay = party();
        let (_, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        let result = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000 + TIMESTAMP_WINDOW_SECS + 1,
        );
        assert!(matches!(result, Err(HandshakeError::Timestamp)));
    }

    #[test]
    fn server_rejects_replayed_hello() {
        let client = party();
        let relay = party();
        let (_, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        let cfg = ServerConfig {
            identity: relay.identity.clone(),
            static_key: relay.static_key.clone(),
        };
        assert!(accept_hello(&hello, &cfg, &mut replay, 1_000_000).is_ok());
        assert!(matches!(
            accept_hello(&hello, &cfg, &mut replay, 1_000_001),
            Err(HandshakeError::Replay)
        ));
    }

    #[test]
    fn hello_is_bound_to_the_relay_static_key() {
        let client = party();
        let relay = party();
        let other = party();
        let (_, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        // Same hello delivered to a different relay must fail signature check.
        let result = accept_hello(
            &hello,
            &ServerConfig {
                identity: other.identity.clone(),
                static_key: other.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        );
        assert!(matches!(result, Err(HandshakeError::ClientSignature)));
    }

    #[test]
    fn confirm_binds_the_transcript() {
        let client = party();
        let relay = party();
        let (ch, hello) = ClientHandshake::start_at(
            ClientConfig {
                identity: client.identity.clone(),
                static_key: client.static_key.clone(),
                relay_static: relay.static_key.public_key(),
                relay_identity: relay.identity.public_key(),
            },
            1_000_000,
        );
        let mut replay = ReplayCache::new(600);
        let (mut reply, _) = accept_hello(
            &hello,
            &ServerConfig {
                identity: relay.identity.clone(),
                static_key: relay.static_key.clone(),
            },
            &mut replay,
            1_000_000,
        )
        .unwrap();
        let mut server: ServerHello = bincode::deserialize(&reply).unwrap();
        server.confirm[0] ^= 1;
        reply = bincode::serialize(&server).unwrap();
        assert!(matches!(ch.finish(&reply), Err(HandshakeError::Confirm)));
    }
}
