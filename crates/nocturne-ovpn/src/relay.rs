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
