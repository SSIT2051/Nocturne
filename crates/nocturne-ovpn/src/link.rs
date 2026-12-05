//! The socket the control channel runs on.
//!
//! OpenVPN carries its control packets in UDP datagrams. This wraps a real
//! socket in the framing above, with a read timeout so a silent peer cannot
//! block a client forever.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use crate::ControlPacket;

/// Largest datagram we will read. Anything bigger is refused rather than
/// truncated into a packet that looks valid.
pub const MAX_DATAGRAM: usize = 65_535;

pub struct UdpLink {
    socket: UdpSocket,
}

impl UdpLink {
    /// Bind locally and set a read timeout.
    pub fn bind(addr: SocketAddr, timeout: Duration) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_read_timeout(Some(timeout))?;
        Ok(Self { socket })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn send(&self, packet: &ControlPacket, to: SocketAddr) -> io::Result<usize> {
        self.socket.send_to(&packet.encode(), to)
    }

    /// Send raw bytes, for data packets which are not control packets.
    pub fn send_raw(&self, bytes: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.socket.send_to(bytes, to)
    }

    /// Read one raw datagram.
    pub fn recv_raw(&self) -> io::Result<(Vec<u8>, SocketAddr)> {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        let (len, from) = self.socket.recv_from(&mut buf)?;
        buf.truncate(len);
        Ok((buf, from))
    }

    /// Read one datagram and decode it. A datagram that does not decode is
    /// reported as an error rather than returned as an empty packet.
    pub fn recv(&self) -> io::Result<(ControlPacket, SocketAddr)> {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        let (len, from) = self.socket.recv_from(&mut buf)?;
        let packet = ControlPacket::decode(&buf[..len])
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a control packet"))?;
        Ok((packet, from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Opcode;

    fn packet(id: u32) -> ControlPacket {
        ControlPacket {
            opcode: Opcode::ControlV1,
            key_id: 0,
            session_id: [0x42u8; 8],
            ack_ids: Vec::new(),
            remote_session_id: None,
            packet_id: id,
            payload: b"tls record bytes".to_vec(),
        }
    }

    #[test]
    fn a_control_packet_crosses_a_real_socket() {
        let timeout = Duration::from_secs(2);
        let a = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("bind a");
        let b = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("bind b");
        let to = b.local_addr().expect("addr");

        let sent = packet(3);
        a.send(&sent, to).expect("send");
        let (received, from) = b.recv().expect("recv");
        assert_eq!(received, sent);
        assert_eq!(from, a.local_addr().expect("addr a"));
    }

    #[test]
    fn a_non_control_datagram_is_refused() {
        let timeout = Duration::from_secs(2);
        let a = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("bind a");
        let b = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("bind b");
        a.socket
            .send_to(b"garbage", b.local_addr().unwrap())
            .expect("send");
        let err = b.recv().expect_err("must be refused");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_silent_peer_times_out_instead_of_hanging() {
        let link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), Duration::from_millis(50))
            .expect("bind");
        let err = link.recv().expect_err("nothing to read");
        assert!(
            matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
            "unexpected kind: {:?}",
            err.kind()
        );
    }
}
