//! Carrying a byte stream over control packets.
//!
//! TLS does not know about OpenVPN packets; it hands us a stream. This
//! fragments that stream into control packets and reassembles it on the other
//! side, so a TLS record may span packets and a packet may hold part of one.

/// Payload size we aim for. Kept well under a typical MTU so a control packet
/// plus its header still fits in one datagram.
pub const CHUNK: usize = 1200;

/// Split a stream into payload-sized chunks for control packets.
pub fn fragment(bytes: &[u8]) -> Vec<&[u8]> {
    if bytes.is_empty() {
        return Vec::new();
    }
    bytes.chunks(CHUNK).collect()
}

/// Reassemble a stream, refusing to grow without bound.
#[derive(Debug, Default)]
pub struct Reassembler {
    buf: Vec<u8>,
    limit: usize,
}

impl Reassembler {
    /// `limit` caps how much we will buffer before the caller must drain.
    pub fn new(limit: usize) -> Self {
        Self { buf: Vec::new(), limit }
    }

    /// Append a chunk. Returns false when the limit would be exceeded, leaving
    /// the buffer untouched so the caller can decide to drop the connection.
    pub fn push(&mut self, chunk: &[u8]) -> bool {
        if self.buf.len() + chunk.len() > self.limit {
            return false;
        }
        self.buf.extend_from_slice(chunk);
        true
    }

    /// Take everything buffered.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_stream_is_one_chunk() {
        let chunks = fragment(b"hello");
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], b"hello");
    }

    #[test]
    fn an_empty_stream_yields_nothing() {
        assert!(fragment(b"").is_empty());
    }

    #[test]
    fn a_large_stream_round_trips_through_chunks() {
        let data: Vec<u8> = (0..(CHUNK * 3 + 17)).map(|i| (i % 251) as u8).collect();
        let chunks = fragment(&data);
        assert_eq!(chunks.len(), 4);
        let mut r = Reassembler::new(1 << 20);
        for chunk in chunks {
            assert!(r.push(chunk));
        }
        assert_eq!(r.take(), data);
        assert!(r.is_empty());
    }

    #[test]
    fn no_chunk_exceeds_the_limit() {
        let data = vec![0u8; CHUNK * 5];
        for chunk in fragment(&data) {
            assert!(chunk.len() <= CHUNK);
        }
    }

    #[test]
    fn the_reassembler_refuses_to_grow_past_its_limit() {
        let mut r = Reassembler::new(10);
        assert!(r.push(&[0u8; 8]));
        assert!(!r.push(&[0u8; 8]));
        assert_eq!(r.len(), 8, "a refused chunk must not be partly stored");
        assert_eq!(r.take(), vec![0u8; 8]);
    }
}
