//! Length-prefixed gossip frames over a TCP connection.
//!
//! One frame is a tag byte and a payload: an announcement, a block
//! request, or a batch of blocks. The reader refuses anything larger than
//! `MAX_FRAME`, so a peer cannot make us allocate without bound.

use std::io::{self, Read, Write};
use std::net::TcpStream;

use crate::gossip::{decode_blocks, encode_blocks, Announcement, BlockRequest};

/// Largest frame accepted from a peer.
pub const MAX_FRAME: usize = 1 << 20;

const TAG_HELLO: u8 = 4;
const TAG_ANNOUNCE: u8 = 1;
const TAG_REQUEST: u8 = 2;
const TAG_BLOCKS: u8 = 3;

/// Opening greeting. Two nodes that disagree on the genesis hash are on
/// different chains and must not exchange blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    pub genesis: [u8; 32],
    pub height: u64,
    pub hash: [u8; 32],
    pub listen_port: u16,
}

impl Hello {
    pub const LEN: usize = 74;

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::LEN);
        out.extend_from_slice(&self.genesis);
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.hash);
        out.extend_from_slice(&self.listen_port.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::LEN {
            return None;
        }
        let mut genesis = [0u8; 32];
        genesis.copy_from_slice(&bytes[..32]);
        let mut height = [0u8; 8];
        height.copy_from_slice(&bytes[32..40]);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&bytes[40..72]);
        let mut port = [0u8; 2];
        port.copy_from_slice(&bytes[72..74]);
        Some(Self {
            genesis,
            height: u64::from_le_bytes(height),
            hash,
            listen_port: u16::from_le_bytes(port),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Hello(Hello),
    Announce(Announcement),
    Request(BlockRequest),
    Blocks(Vec<nocturne_chain::Block>),
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let (tag, payload) = match self {
            Message::Hello(h) => (TAG_HELLO, h.encode()),
            Message::Announce(a) => (TAG_ANNOUNCE, a.encode().to_vec()),
            Message::Request(r) => (TAG_REQUEST, r.encode()),
            Message::Blocks(b) => (TAG_BLOCKS, encode_blocks(b)),
        };
        let mut out = Vec::with_capacity(payload.len() + 1);
        out.push(tag);
        out.extend_from_slice(&payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (tag, payload) = bytes.split_first()?;
        match *tag {
            TAG_HELLO => Hello::decode(payload).map(Message::Hello),
            TAG_ANNOUNCE => Announcement::decode(payload).map(Message::Announce),
            TAG_REQUEST => BlockRequest::decode(payload).map(Message::Request),
            TAG_BLOCKS => decode_blocks(payload).map(Message::Blocks),
            _ => None,
        }
    }
}

/// Write one frame: a 4-byte big-endian length, then the message.
pub fn write_frame(stream: &mut TcpStream, message: &Message) -> io::Result<()> {
    let body = message.encode();
    stream.write_all(&(body.len() as u32).to_be_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

/// Read one frame. Returns `Ok(None)` on a clean close.
pub fn read_frame(stream: &mut TcpStream) -> io::Result<Option<Message>> {
    let mut len = [0u8; 4];
    match stream.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame length out of range",
        ));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Message::decode(&body)
        .map(Some)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "undecodable frame"))
}

/// Exchange greetings with a peer. Returns the peer's hello, or an error
/// when the chains differ.
pub fn handshake(stream: &mut TcpStream, ours: Hello) -> io::Result<Hello> {
    write_frame(stream, &Message::Hello(ours))?;
    match read_frame(stream)? {
        Some(Message::Hello(theirs)) if theirs.genesis == ours.genesis => Ok(theirs),
        Some(Message::Hello(_)) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "peer is on a different chain",
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "peer did not greet us",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn head(height: u64, byte: u8) -> Announcement {
        Announcement {
            height,
            hash: [byte; 32],
        }
    }

    fn hello(genesis: u8, height: u64) -> Hello {
        Hello {
            genesis: [genesis; 32],
            height,
            hash: [0u8; 32],
            listen_port: 9000,
        }
    }

    #[test]
    fn a_hello_round_trips() {
        let greeting = hello(1, 12);
        assert_eq!(Hello::decode(&greeting.encode()), Some(greeting));
        assert_eq!(Hello::decode(&[0u8; 73]), None);
    }

    #[test]
    fn peers_on_the_same_chain_greet_each_other() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, hello(7, 3)).expect("handshake")
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        let theirs = handshake(&mut client, hello(7, 1)).expect("handshake");
        assert_eq!(theirs.height, 3);
        assert_eq!(server.join().expect("join").height, 1);
    }

    #[test]
    fn peers_on_different_chains_are_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, hello(7, 3)).is_err()
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        assert!(handshake(&mut client, hello(9, 1)).is_err());
        assert!(server.join().expect("join"));
    }

    #[test]
    fn every_message_kind_round_trips() {
        let cases = [
            Message::Hello(hello(1, 1)),
            Message::Announce(head(7, 3)),
            Message::Request(BlockRequest {
                from: 8,
                count: 16,
            }),
            Message::Blocks(Vec::new()),
        ];
        for case in cases {
            assert_eq!(Message::decode(&case.encode()), Some(case));
        }
    }

    #[test]
    fn an_unknown_tag_is_rejected() {
        assert_eq!(Message::decode(&[9, 0, 0]), None);
        assert_eq!(Message::decode(&[]), None);
    }

    #[test]
    fn frames_cross_a_real_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let sent = Message::Announce(head(42, 5));

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout");
            read_frame(&mut stream).expect("read").expect("frame")
        });

        let mut client = TcpStream::connect(addr).expect("connect");
        write_frame(&mut client, &sent).expect("write");
        assert_eq!(server.join().expect("join"), sent);
    }

    #[test]
    fn a_zero_length_frame_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            read_frame(&mut stream).map(|_| ())
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        client.write_all(&0u32.to_be_bytes()).expect("write");
        assert!(server.join().expect("join").is_err());
    }
}

/// One sync pass against a peer: greet, ask if it is ahead, apply what it
/// sends until an empty batch arrives.
///
/// Returns the resulting height. A peer on a different chain is an error,
/// not a silent no-op.
pub fn sync_once(
    stream: &mut TcpStream,
    ours: Hello,
    chain: &mut nocturne_chain::Chain,
) -> io::Result<u64> {
    let theirs = handshake(stream, ours)?;
    // A competing head at our height that wins the tie-break: rewind to the
    // block below it and pull the peer's version.
    if theirs.height == chain.height() && theirs.hash < chain.head().hash() {
        let target = chain.height().saturating_sub(1);
        chain
            .rollback_to(target)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("rollback: {e}")))?;
    }
    if theirs.height <= chain.height() {
        return Ok(chain.height());
    }
    let request = BlockRequest {
        from: chain.height() + 1,
        count: BlockRequest::MAX_COUNT,
    };
    write_frame(stream, &Message::Request(request))?;
    loop {
        match read_frame(stream)? {
            Some(Message::Blocks(batch)) if batch.is_empty() => break,
            Some(Message::Blocks(batch)) => {
                for block in &batch {
                    chain.apply_block(block).map_err(|e| {
                        io::Error::new(io::ErrorKind::InvalidData, format!("bad block: {e}"))
                    })?;
                }
            }
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "expected blocks",
                ))
            }
            None => break,
        }
    }
    Ok(chain.height())
}

/// Serve one request from a peer: reply with the blocks it asked for, then
/// an empty batch so the caller knows to stop reading.
pub fn serve_once(stream: &mut TcpStream, blocks: &[nocturne_chain::Block]) -> io::Result<()> {
    match read_frame(stream)? {
        Some(Message::Request(request)) => {
            // blocks[i] sits at height i, so the first block to send for
            // `from` is index `from`, not `from - 1`.
            let start = request.from as usize;
            let end = (start + request.clamped().count as usize).min(blocks.len());
            let batch = blocks.get(start..end).unwrap_or(&[]).to_vec();
            write_frame(stream, &Message::Blocks(batch))?;
            write_frame(stream, &Message::Blocks(Vec::new()))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a block request",
        )),
    }
}

#[cfg(test)]
mod driver_tests {
    use super::*;
    use std::net::TcpListener;
    use nocturne_chain::{genesis, Chain};

    fn chain_at_genesis() -> Chain {
        let (state, block) = genesis(&[], 0);
        Chain::from_genesis(state, block)
    }

    fn greeting(height: u64) -> Hello {
        Hello {
            genesis: [1; 32],
            height,
            hash: [0u8; 32],
            listen_port: 9000,
        }
    }

    #[test]
    fn a_peer_that_is_not_ahead_costs_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(0)).expect("handshake");
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        let mut chain = chain_at_genesis();
        let height = sync_once(&mut client, greeting(0), &mut chain).expect("sync");
        assert_eq!(height, 0);
        server.join().expect("join");
    }

    #[test]
    fn a_peer_ahead_sends_an_empty_batch_and_we_stop() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(9)).expect("handshake");
            let request = read_frame(&mut stream).expect("read");
            assert!(matches!(request, Some(Message::Request(_))));
            write_frame(&mut stream, &Message::Blocks(Vec::new())).expect("write");
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        let mut chain = chain_at_genesis();
        let height = sync_once(&mut client, greeting(0), &mut chain).expect("sync");
        assert_eq!(height, 0, "an empty batch must not change our height");
        server.join().expect("join");
    }

    #[test]
    fn a_foreign_chain_is_an_error_not_a_no_op() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(3)).is_err()
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        let mut chain = chain_at_genesis();
        let mut foreign = greeting(0);
        foreign.genesis = [2; 32];
        assert!(sync_once(&mut client, foreign, &mut chain).is_err());
        assert!(server.join().expect("join"));
    }

    #[test]
    fn a_batch_we_cannot_apply_aborts_the_pass() {
        let (state, genesis_block) = genesis(&[], 0);
        let chain_for_server = Chain::from_genesis(state, genesis_block.clone());
        let served = chain_for_server.head().clone();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(9)).expect("handshake");
            let _ = read_frame(&mut stream).expect("read");
            write_frame(&mut stream, &Message::Blocks(vec![served])).expect("write");
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        let mut chain = chain_at_genesis();
        let err = sync_once(&mut client, greeting(0), &mut chain).expect_err("duplicate block");
        assert!(err.to_string().contains("bad block"), "got: {err}");
        assert_eq!(chain.height(), 0, "a refused block must not advance us");
        server.join().expect("join");
    }

    #[test]
    fn a_late_joiner_reaches_the_head() {
        let validator = nocturne_crypto::Identity::generate();
        let seed = || {
            genesis(
                &[nocturne_chain::GenesisAccount {
                    identity: validator.clone(),
                    balance: 10_000 * nocturne_chain::UNITS_PER_TOKEN,
                    stake: 10_000 * nocturne_chain::UNITS_PER_TOKEN,
                }],
                0,
            )
        };
        let (state, block0) = seed();
        let mut chain_a = Chain::from_genesis(state, block0.clone());
        let block1 = chain_a
            .propose_block(&validator, Vec::new(), 1)
            .expect("propose");
        chain_a.apply_block(&block1).expect("apply on producer");
        assert_eq!(chain_a.height(), 1);
        let head_a = chain_a.head().hash();

        let (state_b, block0_b) = seed();
        let mut chain_b = Chain::from_genesis(state_b, block0_b.clone());
        assert_eq!(chain_b.height(), 0);

        let served = vec![block0.clone(), block1.clone()];
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(1)).expect("handshake");
            serve_once(&mut stream, &served).expect("serve");
        });

        let mut client = TcpStream::connect(addr).expect("connect");
        let height = sync_once(&mut client, greeting(0), &mut chain_b).expect("sync");
        assert_eq!(height, 1, "the late joiner must reach the producer's head");
        assert_eq!(chain_b.head().hash(), head_a);
        server.join().expect("join");
    }

    #[test]
    fn a_competing_head_at_our_height_replaces_ours() {
        let validator = nocturne_crypto::Identity::generate();
        let seed = || {
            genesis(
                &[nocturne_chain::GenesisAccount {
                    identity: validator.clone(),
                    balance: 10_000 * nocturne_chain::UNITS_PER_TOKEN,
                    stake: 10_000 * nocturne_chain::UNITS_PER_TOKEN,
                }],
                0,
            )
        };
        // Two valid blocks at height 1 that differ only in timestamp.
        let (state_a, block0) = seed();
        let mut chain_a = Chain::from_genesis(state_a, block0.clone());
        let (state_b, block0_b) = seed();
        let mut chain_b = Chain::from_genesis(state_b, block0_b.clone());

        // Pick timestamps so the server's head hash is the lower one: the
        // tie-break must favour the peer for this test to exercise reorg.
        let mut server_block = None;
        let mut client_block = None;
        for ts in 1..64u64 {
            let a = chain_a.propose_block(&validator, Vec::new(), ts).expect("propose");
            let b = chain_b.propose_block(&validator, Vec::new(), ts + 1000).expect("propose");
            if a.hash() < b.hash() {
                server_block = Some(a);
                client_block = Some(b);
                break;
            }
        }
        let (server_block, client_block) =
            (server_block.expect("found ordering"), client_block.expect("found ordering"));
        chain_a.apply_block(&server_block).expect("apply on server");
        chain_b.apply_block(&client_block).expect("apply on client");
        assert!(chain_a.head().hash() < chain_b.head().hash(), "precondition");
        assert_ne!(chain_a.head().hash(), chain_b.head().hash());

        let served = vec![block0.clone(), server_block.clone()];
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            handshake(&mut stream, greeting(1)).expect("handshake");
            serve_once(&mut stream, &served).expect("serve");
        });

        let mut client = TcpStream::connect(addr).expect("connect");
        let height = sync_once(&mut client, greeting(1), &mut chain_b).expect("sync");
        assert_eq!(height, 1);
        assert_eq!(chain_b.head().hash(), chain_a.head().hash(), "heads converge");
        server.join().expect("join");
    }

    #[test]
    fn serving_respects_the_requested_range() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let blocks = vec![];
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            serve_once(&mut stream, &blocks).expect("serve")
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        write_frame(
            &mut client,
            &Message::Request(BlockRequest {
                from: 1,
                count: 4,
            }),
        )
        .expect("write");
        assert_eq!(
            read_frame(&mut client).expect("read"),
            Some(Message::Blocks(Vec::new()))
        );
        server.join().expect("join");
    }
}

#[cfg(test)]
mod fuzz_tests {
    use super::*;
    use std::net::TcpListener;

    /// Deterministic xorshift so a failure is reproducible from the seed.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn bytes(&mut self, len: usize) -> Vec<u8> {
            (0..len).map(|_| (self.next() & 0xff) as u8).collect()
        }
    }

    /// Feed hostile buffers to every decoder. Nothing may panic, and a
    /// decoder that accepts input must produce a value we can re-encode.
    #[test]
    fn decoders_survive_random_input() {
        let mut rng = Rng(0x5eed_1234_abcd_0001);
        for _ in 0..20_000 {
            let len = (rng.next() % 96) as usize;
            let buf = rng.bytes(len);

            if let Some(a) = Announcement::decode(&buf) {
                assert_eq!(Announcement::decode(&a.encode()), Some(a));
            }
            if let Some(r) = BlockRequest::decode(&buf) {
                let clamped = r.clamped();
                assert!((1..=BlockRequest::MAX_COUNT).contains(&clamped.count));
            }
            if let Some(h) = Hello::decode(&buf) {
                assert_eq!(Hello::decode(&h.encode()), Some(h));
            }
            let _ = Message::decode(&buf);
        }
    }

    /// A tag byte followed by garbage must never decode to a block batch
    /// that the apply path would then trust.
    #[test]
    fn garbage_after_a_blocks_tag_is_rejected() {
        let mut rng = Rng(0x1234_5678_9abc_def0);
        for _ in 0..5_000 {
            let len = (rng.next() % 64) as usize;
            let mut buf = vec![TAG_BLOCKS];
            buf.extend(rng.bytes(len));
            assert!(Message::decode(&buf).is_none());
        }
    }

    /// Frame lengths at the boundary are handled without allocating wildly.
    #[test]
    fn oversized_frames_are_refused_before_allocation() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            read_frame(&mut stream).map(|_| ())
        });
        let mut client = TcpStream::connect(addr).expect("connect");
        client
            .write_all(&((MAX_FRAME as u32) + 1).to_be_bytes())
            .expect("write");
        assert!(server.join().expect("join").is_err());
    }
}
