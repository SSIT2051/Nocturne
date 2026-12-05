//! Driving a TLS session over the socket.
//!
//! This is the loop a client and a relay both run: read a datagram, hand its
//! payload to TLS, take whatever TLS wants to say next, and send it back as
//! control packets. Nothing here knows about tunnels yet — it gets the
//! encrypted channel established first.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::{ClientConnection, ServerConnection};

use crate::link::UdpLink;
use crate::stream::CHUNK;
use crate::reliability::Reliability;
use crate::{ControlPacket, Opcode};

/// Either end of a session.
pub enum Endpoint {
    Client(ClientConnection),
    Server(ServerConnection),
}

impl Endpoint {
    fn wants_write(&self) -> bool {
        match self {
            Endpoint::Client(c) => c.wants_write(),
            Endpoint::Server(s) => s.wants_write(),
        }
    }

    fn is_handshaking(&self) -> bool {
        match self {
            Endpoint::Client(c) => c.is_handshaking(),
            Endpoint::Server(s) => s.is_handshaking(),
        }
    }

    fn write_tls(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Endpoint::Client(c) => c.write_tls(out).map(|_| ()),
            Endpoint::Server(s) => s.write_tls(out).map(|_| ()),
        }
    }

    fn read_tls(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut slice = bytes;
        match self {
            Endpoint::Client(c) => c.read_tls(&mut slice).map(|_| ()),
            Endpoint::Server(s) => s.read_tls(&mut slice).map(|_| ()),
        }
    }

    fn write_app(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        match self {
            Endpoint::Client(c) => c.writer().write_all(bytes),
            Endpoint::Server(s) => s.writer().write_all(bytes),
        }
    }

    /// Read available plaintext. `read_to_end` would discard everything it
    /// had already read when the reader reports WouldBlock, so this drains in
    /// fixed-size reads and keeps what arrived.
    fn read_app(&mut self) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        let mut reader = match self {
            Endpoint::Client(c) => c.reader(),
            Endpoint::Server(s) => s.reader(),
        };
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    fn process(&mut self) -> io::Result<()> {
        match self {
            Endpoint::Client(c) => c.process_new_packets().map(|_| ()).map_err(io::Error::other),
            Endpoint::Server(s) => s.process_new_packets().map(|_| ()).map_err(io::Error::other),
        }
    }
}

/// A session bound to a peer over a socket.
pub struct Session {
    pub link: UdpLink,
    pub peer: SocketAddr,
    pub endpoint: Endpoint,
    pub reliability: Reliability,
    pub session_id: [u8; 8],
    /// Our peer id, stamped into data packets.
    pub peer_id: u32,
    /// Datagrams dropped by the replay window. A non-zero count after a
    /// handshake means the id accounting is wrong, not the crypto.
    pub dropped: u64,
}

impl Session {
    pub fn new(link: UdpLink, peer: SocketAddr, endpoint: Endpoint, session_id: [u8; 8]) -> Self {
        Self {
            link,
            peer,
            endpoint,
            reliability: Reliability::new(),
            session_id,
            peer_id: 1,
            dropped: 0,
        }
    }

    /// Send the opening control packet.
    pub fn open(&mut self) -> io::Result<()> {
        let packet = ControlPacket {
            opcode: Opcode::ControlHardResetClientV2,
            key_id: 0,
            session_id: self.session_id,
            ack_ids: Vec::new(),
            remote_session_id: None,
            packet_id: self.reliability.next_packet_id(),
            payload: Vec::new(),
        };
        self.link.send(&packet, self.peer).map(|_| ())
    }

    /// Send whatever TLS currently wants to send.
    pub fn flush(&mut self) -> io::Result<()> {
        let mut out = Vec::new();
        while self.endpoint.wants_write() {
            self.endpoint.write_tls(&mut out)?;
        }
        if out.is_empty() {
            return Ok(());
        }
        for chunk in out.chunks(CHUNK) {
            let packet = ControlPacket {
                opcode: Opcode::ControlV1,
                key_id: 0,
                session_id: self.session_id,
                ack_ids: Vec::new(),
                remote_session_id: None,
                packet_id: self.reliability.next_packet_id(),
                payload: chunk.to_vec(),
            };
            self.link.send(&packet, self.peer)?;
        }
        Ok(())
    }

    /// Feed an already-received control packet to the session.
    pub fn feed(&mut self, packet: ControlPacket, from: SocketAddr) -> io::Result<()> {
        if from != self.peer {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "datagram from an unexpected peer",
            ));
        }
        if !self.reliability.accept(packet.packet_id) {
            self.dropped += 1;
            return Ok(());
        }
        if !packet.payload.is_empty() {
            self.endpoint.read_tls(&packet.payload)?;
            self.endpoint.process()?;
        }
        Ok(())
    }

    /// Read one datagram, feed it to TLS, and return whether it carried data.
    pub fn pump_once(&mut self) -> io::Result<bool> {
        let (packet, from) = match self.link.recv() {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(false)
            }
            Err(e) => return Err(e),
        };
        self.feed(packet, from)?;
        Ok(true)
    }

    /// Seal a payload and send it as a data packet.
    pub fn send_data(
        &mut self,
        channel: &mut crate::data::DataChannel,
        payload: &[u8],
    ) -> io::Result<()> {
        let sealed = channel
            .seal(payload)
            .ok_or_else(|| io::Error::other("seal failed"))?;
        let mut buf = Vec::with_capacity(5 + sealed.len());
        buf.push(crate::header_byte(Opcode::DataV2, 0));
        buf.extend_from_slice(&self.peer_id.to_le_bytes());
        buf.extend_from_slice(&sealed);
        self.link.send_raw(&buf, self.peer).map(|_| ())
    }

    /// Receive one data packet, if one is waiting.
    pub fn recv_data(
        &mut self,
        channel: &mut crate::data::DataChannel,
    ) -> io::Result<Option<Vec<u8>>> {
        let (buf, from) = match self.link.recv_raw() {
            Ok(v) => v,
            Err(e)
                if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
            {
                return Ok(None)
            }
            Err(e) => return Err(e),
        };
        if from != self.peer {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected peer"));
        }
        let (opcode, _) = crate::parse_header_byte(*buf.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "empty datagram")
        })?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad opcode"))?;
        if opcode != Opcode::DataV2 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "not a data packet",
            ));
        }
        let body = buf.get(5..).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "short data packet")
        })?;
        Ok(channel.open(body))
    }

    /// Write application bytes into the encrypted channel.
    pub fn write_app(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.endpoint.write_app(bytes)
    }

    /// Read whatever plaintext has arrived. An empty result means nothing is
    /// waiting, not that the channel failed.
    pub fn read_app(&mut self) -> io::Result<Vec<u8>> {
        match self.endpoint.read_app() {
            Ok(bytes) => Ok(bytes),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Exchange until both sides have nothing left to say, up to `rounds`.
    pub fn drive(&mut self, peer: &mut Session, rounds: usize) -> io::Result<()> {
        for _ in 0..rounds {
            self.flush()?;
            let _ = peer.pump_once()?;
            peer.flush()?;
            let _ = self.pump_once()?;
            if !self.is_handshaking() && !peer.is_handshaking() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Run a fixed number of exchanges, regardless of handshake state. Used to
    /// move application data once the channel is up.
    pub fn exchange(&mut self, peer: &mut Session, rounds: usize) -> io::Result<()> {
        for _ in 0..rounds {
            self.flush()?;
            let _ = peer.pump_once()?;
            peer.flush()?;
            let _ = self.pump_once()?;
        }
        Ok(())
    }

    pub fn is_handshaking(&self) -> bool {
        self.endpoint.is_handshaking()
    }
}

/// Bind a client endpoint for a test or a real peer.
pub fn client_endpoint(config: Arc<rustls::ClientConfig>, name: &str) -> io::Result<ClientConnection> {
    let server_name = name
        .to_string()
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad server name"))?;
    ClientConnection::new(config, server_name).map_err(io::Error::other)
}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(200);
