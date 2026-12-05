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
}

impl Session {
    pub fn new(link: UdpLink, peer: SocketAddr, endpoint: Endpoint, session_id: [u8; 8]) -> Self {
        Self {
            link,
            peer,
            endpoint,
            reliability: Reliability::new(),
            session_id,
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
        if from != self.peer {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "datagram from an unexpected peer",
            ));
        }
        if !self.reliability.accept(packet.packet_id) {
            return Ok(false);
        }
        if !packet.payload.is_empty() {
            self.endpoint.read_tls(&packet.payload)?;
            self.endpoint.process()?;
        }
        Ok(true)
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
