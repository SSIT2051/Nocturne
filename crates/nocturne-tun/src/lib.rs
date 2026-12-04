//! A userspace TCP/IP stack for a TUN descriptor.
//!
//! The operating system hands us raw IPv4 packets. Everything above that —
//! the TCP state machine, retransmission, sequence numbers — lives here in
//! [`smoltcp`], because the kernel no longer owns these flows.
//!
//! Two things are forwarded:
//!
//! * **TCP** to any destination, through the local SOCKS5 front end that
//!   already speaks the Nocturne relay protocol;
//! * **DNS** (UDP port 53), re-encoded as DNS over TCP and pushed through the
//!   same front end. Plaintext DNS to the local resolver would leak every
//!   domain, and UDP cannot traverse a SOCKS `CONNECT`.
//!
//! Everything else is dropped. That is deliberate: QUIC and other UDP traffic
//! falls back to TCP, which keeps the leak surface at zero.

pub mod device;
pub mod dns;
pub mod socks;

use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{
    HardwareAddress, IpAddress, IpCidr, IpEndpoint, IpListenEndpoint, Ipv4Packet, TcpPacket,
};

use crate::device::{DeviceIo, TunDevice};
use crate::socks::SocksTarget;

/// The address the interface presents to the operating system.
pub const LOCAL_IP: Ipv4Addr = Ipv4Addr::new(10, 10, 0, 2);
/// Prefix length advertised for [`LOCAL_IP`].
pub const LOCAL_PREFIX: u8 = 32;
/// Default MTU, matching Android's `VpnService` default.
pub const DEFAULT_MTU: usize = 1500;

const TCP_BUFFER: usize = 64 * 1024;
const PENDING_LIMIT: usize = 256 * 1024;

/// Counters the interface reads without locking the packet loop.
#[derive(Default)]
pub struct TunStats {
    pub flows_opened: AtomicU64,
    pub flows_closed: AtomicU64,
    pub bytes_up: AtomicU64,
    pub bytes_down: AtomicU64,
    pub dns_queries: AtomicU64,
    pub dropped: AtomicU64,
}

impl TunStats {
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            flows_opened: self.flows_opened.load(Ordering::Relaxed),
            flows_closed: self.flows_closed.load(Ordering::Relaxed),
            bytes_up: self.bytes_up.load(Ordering::Relaxed),
            bytes_down: self.bytes_down.load(Ordering::Relaxed),
            dns_queries: self.dns_queries.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Snapshot {
    pub flows_opened: u64,
    pub flows_closed: u64,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub dns_queries: u64,
    pub dropped: u64,
}

/// A TCP flow is identified by its full four-tuple, not just the destination
/// port. Two clients connecting to the same host and port are distinct flows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FlowKey {
    src: (Ipv4Addr, u16),
    dst: (Ipv4Addr, u16),
}

struct Flow {
    id: u64,
    key: Option<FlowKey>,
    handle: SocketHandle,
    stream: Option<std::net::TcpStream>,
    to_proxy: VecDeque<u8>,
    proxy_eof: bool,
    tun_eof: bool,
    pending: bool,
}

/// Run the stack until the descriptor reports an unrecoverable error.
#[allow(clippy::needless_range_loop)]
pub fn run<D: DeviceIo>(
    device: D,
    socks: SocketAddr,
    mtu: usize,
    stats: Arc<TunStats>,
) -> io::Result<()> {
    run_with_stop(device, socks, mtu, stats, Arc::new(AtomicBool::new(false)))
}

/// Run the stack until `stop` is set or the descriptor reports an error.
///
/// Android's `nativeStop` sets the flag, so the TUN thread exits promptly
/// instead of waiting for the `VpnService` descriptor to be closed.
#[allow(clippy::needless_range_loop)]
pub fn run_with_stop<D: DeviceIo>(
    device: D,
    socks: SocketAddr,
    mtu: usize,
    stats: Arc<TunStats>,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let mtu = mtu.clamp(576, 9000);
    let mut tun = TunDevice::new(device, mtu);
    let mut config = Config::new(HardwareAddress::Ip);
    config.random_seed = 0x4E4F_4354_5552_4E45;
    let mut iface = Interface::new(config, &mut tun, Instant::now());
    iface.update_ip_addrs(|addrs| {
        let _ = addrs.push(IpCidr::new(
            IpAddress::Ipv4(smoltcp::wire::Ipv4Address::new(10, 10, 0, 2)),
            LOCAL_PREFIX,
        ));
    });
    // A TUN interface sees packets addressed to every host, so the stack has
    // to claim all of them rather than only the interface address. AnyIP only
    // accepts a foreign destination when a route points at one of our own
    // addresses, hence the default route through the interface itself.
    iface.set_any_ip(true);
    iface
        .routes_mut()
        .add_default_ipv4_route(smoltcp::wire::Ipv4Address::new(10, 10, 0, 2))
        .expect("default route");

    let mut sockets = SocketSet::new(Vec::new());
    let mut flows: Vec<Flow> = Vec::new();
    let mut next_id: u64 = 1;

    let (ready_tx, ready_rx): (Sender<(u64, io::Result<std::net::TcpStream>)>, Receiver<_>) =
        mpsc::channel();
    let (dns_tx, dns_rx): (Sender<(IpEndpoint, Vec<u8>)>, Receiver<_>) = mpsc::channel();

    let mut dns_socket = udp::Socket::new(
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 8192]),
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 8192]),
    );
    dns_socket
        .bind(IpListenEndpoint {
            addr: None,
            port: 53,
        })
        .map_err(|_| io::Error::other("cannot bind the DNS socket"))?;
    let dns_handle = sockets.add(dns_socket);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // 1. Pull packets, and open a listener for every new SYN.
        tun.drain();
        let mut wanted: Vec<FlowKey> = Vec::new();
        for packet in tun.pending() {
            if let Some(key) = syn_tuple(packet) {
                let busy = flows.iter().any(|flow| flow.key == Some(key));
                if !busy {
                    wanted.push(key);
                }
            }
        }
        for key in wanted {
            let (address, port) = key.dst;
            let mut socket = tcp::Socket::new(
                tcp::SocketBuffer::new(vec![0; TCP_BUFFER]),
                tcp::SocketBuffer::new(vec![0; TCP_BUFFER]),
            );
            if socket
                .listen(IpListenEndpoint {
                    addr: Some(IpAddress::Ipv4(address.into())),
                    port,
                })
                .is_err()
            {
                stats.dropped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let handle = sockets.add(socket);
            flows.push(Flow {
                id: 0,
                key: Some(key),
                handle,
                stream: None,
                to_proxy: VecDeque::new(),
                proxy_eof: false,
                tun_eof: false,
                pending: true,
            });
        }

        // 2. Completed SOCKS handshakes.
        loop {
            match ready_rx.try_recv() {
                Ok((id, Ok(stream))) => {
                    if let Some(flow) = flows.iter_mut().find(|flow| flow.id == id) {
                        let _ = stream.set_nonblocking(true);
                        let _ = stream.set_nodelay(true);
                        flow.stream = Some(stream);
                    }
                }
                Ok((id, Err(error))) => {
                    tracing::debug!(id, %error, "proxy connection failed");
                    if let Some(flow) = flows.iter_mut().find(|flow| flow.id == id) {
                        flow.proxy_eof = true;
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }

        // 3. DNS answers.
        while let Ok((endpoint, payload)) = dns_rx.try_recv() {
            let socket = sockets.get_mut::<udp::Socket>(dns_handle);
            let _ = socket.send_slice(&payload, endpoint);
        }

        // 4. Move packets.
        iface.poll(Instant::now(), &mut tun, &mut sockets);

        // 5. Turn accepted sockets into proxied flows.
        for index in 0..flows.len() {
            if !flows[index].pending {
                continue;
            }
            let handle = flows[index].handle;
            let socket = sockets.get_mut::<tcp::Socket>(handle);
            if !socket.is_open() {
                flows[index].pending = false;
                flows[index].proxy_eof = true;
                continue;
            }
            if let Some(remote) = socket.remote_endpoint() {
                let id = next_id;
                next_id += 1;
                flows[index].pending = false;
                flows[index].id = id;
                if let Some(local) = socket.local_endpoint() {
                    let (IpAddress::Ipv4(remote_ip), IpAddress::Ipv4(local_ip)) =
                        (remote.addr, local.addr);
                    flows[index].key = Some(FlowKey {
                        src: (Ipv4Addr::from(remote_ip.0), remote.port),
                        dst: (Ipv4Addr::from(local_ip.0), local.port),
                    });
                }
                stats.flows_opened.fetch_add(1, Ordering::Relaxed);
                let target = SocksTarget {
                    host: remote.addr.to_string(),
                    port: remote.port,
                };
                let tx = ready_tx.clone();
                thread::spawn(move || {
                    let result = socks::connect(socks, &target);
                    let _ = tx.send((id, result));
                });
            }
        }

        // 6. Pump bytes.
        let mut finished: Vec<usize> = Vec::new();
        for index in 0..flows.len() {
            let flow = &mut flows[index];
            if flow.pending {
                continue;
            }
            let socket = sockets.get_mut::<tcp::Socket>(flow.handle);

            while socket.can_recv() && flow.to_proxy.len() < PENDING_LIMIT {
                let mut chunk = [0u8; 4096];
                match socket.recv_slice(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        flow.to_proxy.extend(&chunk[..n]);
                        stats.bytes_up.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    Err(_) => break,
                }
            }

            if let Some(stream) = flow.stream.as_mut() {
                while !flow.to_proxy.is_empty() {
                    let (front, _) = flow.to_proxy.as_slices();
                    match std::io::Write::write(stream, front) {
                        Ok(0) => break,
                        Ok(n) => {
                            flow.to_proxy.drain(..n);
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            flow.proxy_eof = true;
                            break;
                        }
                    }
                }

                while socket.can_send() && !flow.proxy_eof {
                    let mut chunk = [0u8; 8192];
                    match std::io::Read::read(stream, &mut chunk) {
                        Ok(0) => {
                            flow.proxy_eof = true;
                        }
                        Ok(n) => {
                            let mut offset = 0;
                            while offset < n {
                                match socket.send_slice(&chunk[offset..n]) {
                                    Ok(sent) => offset += sent,
                                    Err(_) => break,
                                }
                            }
                            stats.bytes_down.fetch_add(offset as u64, Ordering::Relaxed);
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            flow.proxy_eof = true;
                        }
                    }
                }
            }

            if flow.proxy_eof && !flow.tun_eof && socket.may_send() {
                socket.close();
                flow.tun_eof = true;
            }
            if !socket.is_open() {
                finished.push(index);
            }
        }

        for index in finished.into_iter().rev() {
            let flow = flows.remove(index);
            sockets.remove(flow.handle);
            stats.flows_closed.fetch_add(1, Ordering::Relaxed);
        }

        // 7. DNS queries.
        loop {
            let socket = sockets.get_mut::<udp::Socket>(dns_handle);
            match socket.recv() {
                Ok((payload, meta)) => {
                    let endpoint = meta.endpoint;
                    stats.dns_queries.fetch_add(1, Ordering::Relaxed);
                    let tx = dns_tx.clone();
                    let query = payload.to_vec();
                    thread::spawn(move || {
                        if let Ok(answer) = dns::resolve_over_tcp(socks, &query) {
                            let _ = tx.send((endpoint, answer));
                        }
                    });
                }
                Err(_) => break,
            }
        }

        // 8. Sleep until the next timer or packet.
        let delay = iface
            .poll_delay(Instant::now(), &sockets)
            .map(|delay| Duration::from_micros(delay.total_micros()))
            .unwrap_or(Duration::from_millis(10))
            .clamp(Duration::from_millis(1), Duration::from_millis(10));
        tun.wait(delay)?;
    }
    Ok(())
}

/// Return the full four-tuple of a fresh TCP SYN, if this packet is one.
fn syn_tuple(packet: &[u8]) -> Option<FlowKey> {
    let ipv4 = Ipv4Packet::new_checked(packet).ok()?;
    if ipv4.next_header() != smoltcp::wire::IpProtocol::Tcp {
        return None;
    }
    let tcp = TcpPacket::new_checked(ipv4.payload()).ok()?;
    if !tcp.syn() || tcp.ack() {
        return None;
    }
    Some(FlowKey {
        src: (ipv4.src_addr().into(), tcp.src_port()),
        dst: (ipv4.dst_addr().into(), tcp.dst_port()),
    })
}

/// Return the destination of a fresh TCP SYN, if this packet is one.
#[cfg(test)]
fn syn_destination(packet: &[u8]) -> Option<(Ipv4Addr, u16)> {
    syn_tuple(packet).map(|key| key.dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::ScriptedDevice;
    use smoltcp::wire::{Ipv4Address, Ipv4Packet, Ipv4Repr, TcpControl, TcpRepr, TcpSeqNumber};

    fn syn_packet(source: (u8, u8, u8, u8), source_port: u16, destination_port: u16) -> Vec<u8> {
        let src = Ipv4Address::new(source.0, source.1, source.2, source.3);
        let dst = Ipv4Address::new(93, 184, 216, 34);
        let tcp = TcpRepr {
            src_port: source_port,
            dst_port: destination_port,
            control: TcpControl::Syn,
            seq_number: TcpSeqNumber(1000),
            ack_number: None,
            window_len: 64240,
            window_scale: None,
            max_seg_size: Some(1460),
            sack_permitted: false,
            sack_ranges: [None, None, None],
            payload: &[],
        };
        let ipv4 = Ipv4Repr {
            src_addr: src,
            dst_addr: dst,
            next_header: smoltcp::wire::IpProtocol::Tcp,
            payload_len: tcp.buffer_len(),
            hop_limit: 64,
        };
        let mut buffer = vec![0u8; ipv4.buffer_len() + tcp.buffer_len()];
        let mut packet = Ipv4Packet::new_unchecked(&mut buffer[..]);
        ipv4.emit(&mut packet, &Default::default());
        let mut tcp_packet = smoltcp::wire::TcpPacket::new_unchecked(packet.payload_mut());
        tcp.emit(
            &mut tcp_packet,
            &IpAddress::Ipv4(src),
            &IpAddress::Ipv4(dst),
            &Default::default(),
        );
        buffer
    }

    #[test]
    fn a_syn_is_recognised_with_its_destination() {
        let packet = syn_packet((10, 0, 0, 5), 51234, 443);
        let ipv4 = Ipv4Packet::new_checked(packet.as_slice()).unwrap();
        assert!(ipv4.verify_checksum(), "ip checksum");
        let tcp = TcpPacket::new_checked(ipv4.payload()).unwrap();
        assert!(
            tcp.verify_checksum(
                &smoltcp::wire::IpAddress::Ipv4(ipv4.src_addr()),
                &smoltcp::wire::IpAddress::Ipv4(ipv4.dst_addr())
            ),
            "tcp checksum"
        );
        assert_eq!(
            syn_destination(&packet),
            Some((Ipv4Addr::new(93, 184, 216, 34), 443))
        );
    }

    #[test]
    fn non_tcp_packets_are_ignored() {
        let mut packet = vec![0u8; 40];
        packet[0] = 0x45;
        packet[9] = 17;
        assert_eq!(syn_destination(&packet), None);
    }

    #[test]
    fn flows_are_keyed_by_the_full_four_tuple() {
        let first = syn_tuple(&syn_packet((10, 0, 0, 5), 40_000, 443)).unwrap();
        let second = syn_tuple(&syn_packet((10, 0, 0, 5), 40_001, 443)).unwrap();
        assert_eq!(first.dst, second.dst);
        assert_ne!(first.src, second.src);
        assert_ne!(first, second);
    }

    #[test]
    fn run_with_stop_exits_promptly() {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(TunStats::default());
        let thread_stop = stop.clone();
        let handle = thread::spawn(move || {
            run_with_stop(
                ScriptedDevice::new(),
                "127.0.0.1:9".parse().unwrap(),
                DEFAULT_MTU,
                stats,
                thread_stop,
            )
        });
        thread::sleep(Duration::from_millis(30));
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap().expect("the TUN loop exits cleanly");
    }

    #[test]
    fn a_listener_answers_a_syn_with_a_syn_ack() {
        let mut device = ScriptedDevice::new();
        device.rx.push_back(syn_packet((10, 0, 0, 5), 40000, 8443));

        // A single pass of the loop with no proxy behind it.
        let stats = Arc::new(TunStats::default());
        let (address, port) = syn_destination(device.rx.front().unwrap().as_slice()).unwrap();
        let mut tun = TunDevice::new(&mut device, DEFAULT_MTU);
        let mut config = Config::new(HardwareAddress::Ip);
        config.random_seed = 7;
        let mut iface = Interface::new(config, &mut tun, Instant::now());
        iface.update_ip_addrs(|addrs| {
            let _ = addrs.push(IpCidr::new(
                IpAddress::Ipv4(smoltcp::wire::Ipv4Address::new(10, 10, 0, 2)),
                LOCAL_PREFIX,
            ));
        });
        iface.set_any_ip(true);
        iface
            .routes_mut()
            .add_default_ipv4_route(smoltcp::wire::Ipv4Address::new(10, 10, 0, 2))
            .unwrap();
        let mut sockets = SocketSet::new(Vec::new());

        let mut socket = tcp::Socket::new(
            tcp::SocketBuffer::new(vec![0; TCP_BUFFER]),
            tcp::SocketBuffer::new(vec![0; TCP_BUFFER]),
        );
        socket
            .listen(IpListenEndpoint {
                addr: Some(IpAddress::Ipv4(address.into())),
                port,
            })
            .unwrap();
        sockets.add(socket);

        tun.drain();
        iface.poll(Instant::now(), &mut tun, &mut sockets);

        let reply = device.tx.first().expect("the stack should answer");
        let ipv4 = Ipv4Packet::new_checked(reply.as_slice()).unwrap();
        let tcp = TcpPacket::new_checked(ipv4.payload()).unwrap();
        assert!(tcp.syn() && tcp.ack());
        assert_eq!(tcp.src_port(), 8443);
        assert_eq!(stats.flows_opened.load(Ordering::Relaxed), 0);
    }
}
