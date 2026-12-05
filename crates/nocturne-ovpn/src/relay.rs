//! Forwarding tunnel traffic to the internet.
//!
//! A relay owns one established session and one outbound socket. Packets
//! decrypted from the client go out to the destination; replies come back and
//! are sealed to the client.

use std::io;
use std::net::{SocketAddr, UdpSocket};

use crate::data::DataChannel;
use crate::session::Session;

pub struct Relay {
    pub session: Session,
    pub channel: DataChannel,
    outbound: UdpSocket,
}

impl Relay {
    /// Build a relay over an established session. `outbound` is the socket
    /// used to reach the destination network.
    pub fn new(session: Session, channel: DataChannel, outbound: UdpSocket) -> Self {
        Self {
            session,
            channel,
            outbound,
        }
    }

    pub fn outbound_addr(&self) -> io::Result<SocketAddr> {
        self.outbound.local_addr()
    }

    /// Move at most one packet in each direction.
    /// Returns how many packets were forwarded.
    pub fn pump(&mut self, destination: SocketAddr) -> io::Result<usize> {
        let mut forwarded = 0;

        if let Some(payload) = self.session.recv_data(&mut self.channel)? {
            self.outbound.send_to(&payload, destination)?;
            forwarded += 1;
        }

        let mut buf = vec![0u8; 65_535];
        match self.outbound.recv_from(&mut buf) {
            Ok((len, _from)) => {
                self.session.send_data(&mut self.channel, &buf[..len])?;
                forwarded += 1;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e),
        }

        Ok(forwarded)
    }
}

/// A relay that accepts its first client and then behaves as [`Relay`]'s
/// session side.
pub struct RelayServer {
    link: Option<crate::link::UdpLink>,
    config: std::sync::Arc<rustls::ServerConfig>,
    pub session: Option<Session>,
    pub session_id: [u8; 8],
}

impl RelayServer {
    pub fn bind(addr: SocketAddr, config: std::sync::Arc<rustls::ServerConfig>) -> io::Result<Self> {
        let link = crate::link::UdpLink::bind(addr, std::time::Duration::from_millis(100))?;
        Ok(Self {
            link: Some(link),
            config,
            session: None,
            session_id: [0x5a; 8],
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        match &self.link {
            Some(link) => link.local_addr(),
            None => self
                .session
                .as_ref()
                .ok_or_else(|| io::Error::other("relay has no socket"))?
                .link
                .local_addr(),
        }
    }

    /// Advance one step. Creates a session from the first datagram, then pumps
    /// the handshake. Returns false when nothing was waiting.
    pub fn poll(&mut self) -> io::Result<bool> {
        if let Some(session) = self.session.as_mut() {
            session.pump_once()?;
            session.flush()?;
            return Ok(true);
        }

        let link = self.link.as_ref().ok_or_else(|| io::Error::other("no link"))?;
        let (buf, from) = match link.recv_raw() {
            Ok(v) => v,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Ok(false)
            }
            Err(e) => return Err(e),
        };
        let packet = crate::ControlPacket::decode(&buf)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a control packet"))?;

        let tls = rustls::ServerConnection::new(self.config.clone()).map_err(io::Error::other)?;
        let link = self.link.take().expect("link present");
        let mut session = Session::new(link, from, crate::session::Endpoint::Server(tls), self.session_id);
        session.feed(packet, from)?;
        session.flush()?;
        self.session = Some(session);
        Ok(true)
    }

    pub fn is_handshaking(&self) -> bool {
        self.session.as_ref().is_none_or(|s| s.is_handshaking())
    }
}
