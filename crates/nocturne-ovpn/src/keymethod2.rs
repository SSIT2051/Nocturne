//! Key method 2: the exchange that runs once TLS is up.
//!
//! The client sends its random, its options string, and its credentials over
//! the TLS channel; the server replies with its random. Both sides then expand
//! the TLS master secret into key material. Passwords never appear in `Debug`
//! output, and a malformed message is refused rather than half-parsed.

use crate::keys::KEY_ID_STRIDE;
use crate::prf::prf;

/// Bytes of key material derived per session: four key-id slots.
pub const MATERIAL_LEN: usize = KEY_ID_STRIDE * 4;

/// Client to server, after TLS.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientRequest {
    pub key_source: [u8; 32],
    pub options: String,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for ClientRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientRequest")
            .field("key_source", &"<32 bytes>")
            .field("options", &self.options)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Server to client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerReply {
    pub key_source: [u8; 32],
    pub options: String,
}

fn push_str(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(value.as_bytes());
    out.push(0);
}

fn take_str(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    let rest = bytes.get(*cursor..)?;
    let end = rest.iter().position(|b| *b == 0)?;
    let value = std::str::from_utf8(&rest[..end]).ok()?.to_string();
    *cursor += end + 1;
    Some(value)
}

impl ClientRequest {
    /// Key method byte, random, then three NUL-terminated strings.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 32 + self.options.len() + self.username.len() + self.password.len() + 3);
        out.push(2);
        out.extend_from_slice(&self.key_source);
        push_str(&mut out, &self.options);
        push_str(&mut out, &self.username);
        push_str(&mut out, &self.password);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.first() != Some(&2) {
            return None;
        }
        let key_source: [u8; 32] = bytes.get(1..33)?.try_into().ok()?;
        let mut cursor = 33;
        Some(Self {
            key_source,
            options: take_str(bytes, &mut cursor)?,
            username: take_str(bytes, &mut cursor)?,
            password: take_str(bytes, &mut cursor)?,
        })
    }
}

impl ServerReply {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 32 + self.options.len() + 1);
        out.push(2);
        out.extend_from_slice(&self.key_source);
        push_str(&mut out, &self.options);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.first() != Some(&2) {
            return None;
        }
        let key_source: [u8; 32] = bytes.get(1..33)?.try_into().ok()?;
        let mut cursor = 33;
        Some(Self {
            key_source,
            options: take_str(bytes, &mut cursor)?,
        })
    }
}

/// Expand the TLS master secret into key material for this session.
///
/// The session ids are part of the seed, so two sessions on the same TLS
/// connection cannot end up with the same keys.
pub fn expand(
    master: &[u8],
    client_random: &[u8; 32],
    server_random: &[u8; 32],
    client_sid: &[u8; 8],
    server_sid: &[u8; 8],
) -> Vec<u8> {
    let seed = [
        client_random.as_slice(),
        server_random.as_slice(),
        client_sid.as_slice(),
        server_sid.as_slice(),
    ]
    .concat();
    let key2 = prf(master, b"OpenVPN master secret", &seed, 48);
    prf(&key2, b"OpenVPN key expansion", &seed, MATERIAL_LEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> ClientRequest {
        ClientRequest {
            key_source: [7; 32],
            options: "V4,dev-type tun,link-mtu 1549".into(),
            username: "tahmid".into(),
            password: "hunter2".into(),
        }
    }

    #[test]
    fn a_request_round_trips() {
        let r = request();
        assert_eq!(ClientRequest::decode(&r.encode()), Some(r));
    }

    #[test]
    fn a_reply_round_trips() {
        let r = ServerReply { key_source: [9; 32], options: "V4".into() };
        assert_eq!(ServerReply::decode(&r.encode()), Some(r));
    }

    #[test]
    fn the_password_is_never_printed() {
        let text = format!("{:?}", request());
        assert!(!text.contains("hunter2"), "password leaked: {text}");
        assert!(text.contains("tahmid"), "username should stay visible");
    }

    #[test]
    fn a_wrong_key_method_byte_is_refused() {
        let mut bytes = request().encode();
        bytes[0] = 1;
        assert!(ClientRequest::decode(&bytes).is_none());
    }

    #[test]
    fn a_truncated_message_is_refused() {
        let bytes = request().encode();
        for cut in [0usize, 1, 20, 32, 40] {
            assert!(ClientRequest::decode(&bytes[..cut]).is_none(), "accepted {cut}");
        }
    }

    #[test]
    fn expansion_is_deterministic_and_session_bound() {
        let master = [1u8; 48];
        let a = expand(&master, &[2; 32], &[3; 32], &[4; 8], &[5; 8]);
        assert_eq!(a.len(), MATERIAL_LEN);
        assert_eq!(a, expand(&master, &[2; 32], &[3; 32], &[4; 8], &[5; 8]));
        let other = expand(&master, &[2; 32], &[3; 32], &[4; 8], &[6; 8]);
        assert_ne!(a, other, "a different session id must change the keys");
    }

    #[test]
    fn a_different_master_secret_changes_the_keys() {
        let one = expand(&[1; 48], &[2; 32], &[3; 32], &[4; 8], &[5; 8]);
        let two = expand(&[9; 48], &[2; 32], &[3; 32], &[4; 8], &[5; 8]);
        assert_ne!(one, two);
    }
}
