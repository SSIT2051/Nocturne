//! Length prefixed AEAD framing.

use nocturne_crypto::aead;

/// Largest plaintext a single frame may carry.
pub const MAX_PAYLOAD: usize = 1 << 20;

/// Domain separator mixed into every frame's AAD.
const FRAME_AAD: &[u8] = b"nocturne/frame/v1";

/// Errors produced by the framing layer.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("frame exceeds maximum payload size")]
    TooLarge,
    #[error("malformed frame")]
    Malformed,
    #[error("frame authentication failed")]
    Auth,
}

/// A directional AEAD codec.
///
/// `seal` and `open` maintain independent counters. `open` only advances its
/// counter on success, so a forged frame cannot desynchronise a session.
#[derive(Debug)]
pub struct FrameCodec {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    send_counter: u64,
    recv_counter: u64,
    max_payload: usize,
}

impl Drop for FrameCodec {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.send_key.zeroize();
        self.recv_key.zeroize();
    }
}

impl FrameCodec {
    /// Create a codec from the two directional keys.
    pub fn new(send_key: [u8; 32], recv_key: [u8; 32]) -> Self {
        Self {
            send_key,
            recv_key,
            send_counter: 0,
            recv_counter: 0,
            max_payload: MAX_PAYLOAD,
        }
    }

    /// Override the maximum payload size (mainly for tests).
    pub fn with_max_payload(mut self, max: usize) -> Self {
        self.max_payload = max;
        self
    }

    /// Number of frames sealed so far.
    pub fn send_counter(&self) -> u64 {
        self.send_counter
    }

    /// Number of frames opened so far.
    pub fn recv_counter(&self) -> u64 {
        self.recv_counter
    }

    /// Encrypt one payload into a length prefixed frame.
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, FrameError> {
        if plaintext.len() > self.max_payload {
            return Err(FrameError::TooLarge);
        }
        let len = u32::try_from(plaintext.len()).map_err(|_| FrameError::TooLarge)?;
        let header = len.to_be_bytes();
        let mut aad = Vec::with_capacity(FRAME_AAD.len() + 4);
        aad.extend_from_slice(FRAME_AAD);
        aad.extend_from_slice(&header);
        let nonce = aead::nonce(self.send_counter, 1);
        let ct =
            aead::seal(&self.send_key, &nonce, &aad, plaintext).map_err(|_| FrameError::Auth)?;
        self.send_counter += 1;

        let mut out = Vec::with_capacity(4 + ct.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Decrypt one complete frame produced by the peer.
    pub fn open(&mut self, frame: &[u8]) -> Result<Vec<u8>, FrameError> {
        if frame.len() < 4 + aead::TAG_LEN {
            return Err(FrameError::Malformed);
        }
        let (header, body) = frame.split_at(4);
        let len = u32::from_be_bytes(header.try_into().expect("4 bytes")) as usize;
        if len > self.max_payload || body.len() != len + aead::TAG_LEN {
            return Err(FrameError::Malformed);
        }
        let mut aad = Vec::with_capacity(FRAME_AAD.len() + 4);
        aad.extend_from_slice(FRAME_AAD);
        aad.extend_from_slice(header);
        let nonce = aead::nonce(self.recv_counter, 1);
        let pt = aead::open(&self.recv_key, &nonce, &aad, body).map_err(|_| FrameError::Auth)?;
        self.recv_counter += 1;
        Ok(pt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (FrameCodec, FrameCodec) {
        let a = [1u8; 32];
        let b = [2u8; 32];
        (FrameCodec::new(a, b), FrameCodec::new(b, a))
    }

    #[test]
    fn roundtrip_many_frames() {
        let (mut c, mut s) = pair();
        for i in 0..100u32 {
            let msg = format!("frame {i}");
            let f = c.seal(msg.as_bytes()).unwrap();
            assert_eq!(s.open(&f).unwrap(), msg.as_bytes());
        }
    }

    #[test]
    fn replay_is_rejected() {
        let (mut c, mut s) = pair();
        let f = c.seal(b"once").unwrap();
        assert!(s.open(&f).is_ok());
        assert!(s.open(&f).is_err());
    }

    #[test]
    fn reordering_is_rejected() {
        let (mut c, mut s) = pair();
        let f1 = c.seal(b"one").unwrap();
        let f2 = c.seal(b"two").unwrap();
        assert!(s.open(&f2).is_err());
        assert!(s.open(&f1).is_ok());
    }

    #[test]
    fn tampering_is_rejected_and_does_not_advance_counter() {
        let (mut c, mut s) = pair();
        let mut f = c.seal(b"payload").unwrap();
        let idx = f.len() - 1;
        f[idx] ^= 0x80;
        assert!(s.open(&f).is_err());
        assert_eq!(s.recv_counter(), 0);
        let good = c.seal(b"payload").unwrap();
        // The forged frame consumed a send counter, so the peer must resync by
        // sending again; the important property is that the receiver's counter
        // did not move.
        assert!(s.open(&good).is_err());
        assert_eq!(s.recv_counter(), 0);
    }

    #[test]
    fn oversized_payload_is_refused() {
        let (mut c, _s) = pair();
        let big = vec![0u8; MAX_PAYLOAD + 1];
        assert!(matches!(c.seal(&big), Err(FrameError::TooLarge)));
    }

    #[test]
    fn truncated_frame_is_malformed() {
        let (mut c, mut s) = pair();
        let f = c.seal(b"hello").unwrap();
        assert!(matches!(
            s.open(&f[..f.len() - 1]),
            Err(FrameError::Malformed)
        ));
    }

    #[test]
    fn length_prefix_is_authenticated() {
        let (mut c, mut s) = pair();
        let f = c.seal(b"hello").unwrap();
        let mut forged = f.clone();
        forged[3] ^= 1;
        assert!(s.open(&forged).is_err());
    }

    #[test]
    fn empty_payload_roundtrips() {
        let (mut c, mut s) = pair();
        let f = c.seal(b"").unwrap();
        assert_eq!(s.open(&f).unwrap(), b"");
    }
}
