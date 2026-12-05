//! The tunnel device and what the relay pushes to it.
//!
//! `TunDevice` is the seam between the protocol and the operating system.
//! The simulated device is what the tests run against; a real `/dev/net/tun`
//! adapter implements the same trait on a machine that has one.

use std::collections::VecDeque;
use std::io;
use std::net::Ipv4Addr;

use crate::data::DataChannel;
use crate::session::Session;

pub trait TunDevice {
    fn name(&self) -> &str;
    /// Read one IP packet. Returns `WouldBlock` when nothing is queued.
    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<usize>;
}

/// A device that keeps packets in memory.
pub struct SimulatedTun {
    name: String,
    inbound: VecDeque<Vec<u8>>,
    pub written: Vec<Vec<u8>>,
}

impl SimulatedTun {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            inbound: VecDeque::new(),
            written: Vec::new(),
        }
    }

    /// Queue a packet as if the host stack had produced it.
    pub fn push(&mut self, packet: &[u8]) {
        self.inbound.push_back(packet.to_vec());
    }
}

impl TunDevice for SimulatedTun {
    fn name(&self) -> &str {
        &self.name
    }

    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.inbound.pop_front() {
            Some(packet) => {
                let len = packet.len().min(buf.len());
                buf[..len].copy_from_slice(&packet[..len]);
                Ok(len)
            }
            None => Err(io::Error::new(io::ErrorKind::WouldBlock, "empty")),
        }
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<usize> {
        self.written.push(packet.to_vec());
        Ok(packet.len())
    }
}

/// What the server told us to configure.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PushedConfig {
    pub address: Option<Ipv4Addr>,
    pub netmask: Option<Ipv4Addr>,
    pub routes: Vec<(Ipv4Addr, Ipv4Addr, Ipv4Addr)>,
    pub dns: Vec<Ipv4Addr>,
}

/// Read the `push` options a server sends.
pub fn parse_pushed(options: &str) -> PushedConfig {
    let mut config = PushedConfig::default();
    for line in options.split(',') {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["ifconfig", addr, mask, ..] => {
                config.address = addr.parse().ok();
                config.netmask = mask.parse().ok();
            }
            ["route", network, mask, rest @ ..] => {
                if let (Ok(n), Ok(m)) = (network.parse(), mask.parse()) {
                    let gateway = rest
                        .first()
                        .and_then(|g| g.parse().ok())
                        .unwrap_or(Ipv4Addr::UNSPECIFIED);
                    config.routes.push((n, m, gateway));
                }
            }
            ["dhcp-option", "DNS", server, ..] => {
                if let Ok(addr) = server.parse() {
                    config.dns.push(addr);
                }
            }
            _ => {}
        }
    }
    config
}

/// Move at most one packet each way between the device and the tunnel.
/// Returns the number of packets moved.
pub fn pump_tunnel(
    session: &mut Session,
    channel: &mut DataChannel,
    tun: &mut dyn TunDevice,
) -> io::Result<usize> {
    let mut moved = 0;

    if let Some(packet) = session.recv_data(channel)? {
        tun.write_packet(&packet)?;
        moved += 1;
    }

    let mut buf = vec![0u8; 65_535];
    match tun.read_packet(&mut buf) {
        Ok(len) => {
            session.send_data(channel, &buf[..len])?;
            moved += 1;
        }
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
        Err(e) => return Err(e),
    }

    Ok(moved)
}

/// A real `/dev/net/tun` device. Opening one needs root or `CAP_NET_ADMIN`.
#[cfg(target_os = "linux")]
pub struct LinuxTun {
    file: std::fs::File,
    name: String,
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct IfReq {
    name: [u8; 16],
    flags: i16,
    _pad: [u8; 22],
}

#[cfg(target_os = "linux")]
const TUNSETIFF: u64 = 0x4004_54ca;
#[cfg(target_os = "linux")]
const IFF_TUN: i16 = 0x0001;
#[cfg(target_os = "linux")]
const IFF_NO_PI: i16 = 0x1000;

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

#[cfg(target_os = "linux")]
impl LinuxTun {
    pub const PATH: &'static str = "/dev/net/tun";

    pub fn open(name: &str) -> io::Result<Self> {
        use std::os::fd::AsRawFd;

        if name.len() >= 16 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "interface name must be shorter than 16 bytes",
            ));
        }

        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(Self::PATH)?;

        let mut req = IfReq {
            name: [0u8; 16],
            flags: IFF_TUN | IFF_NO_PI,
            _pad: [0u8; 22],
        };
        req.name[..name.len()].copy_from_slice(name.as_bytes());

        #[allow(unsafe_code)]
        let rc = unsafe { ioctl(file.as_raw_fd(), TUNSETIFF, &mut req as *mut IfReq) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(Self {
            file,
            name: name.to_string(),
        })
    }
}

#[cfg(target_os = "linux")]
impl TunDevice for LinuxTun {
    fn name(&self) -> &str {
        &self.name
    }

    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use std::io::Read;
        self.file.read(buf)
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<usize> {
        use std::io::Write;
        self.file.write(packet)
    }
}

/// Applying a pushed configuration to the operating system. A real
/// implementation runs `ip addr`, `ip route` and rewrites the resolver; it
/// needs root, so tests use [`RecordingApplier`].
pub trait ConfigApplier {
    fn set_address(&mut self, address: Ipv4Addr, netmask: Ipv4Addr) -> io::Result<()>;
    fn add_route(&mut self, network: Ipv4Addr, netmask: Ipv4Addr, gateway: Ipv4Addr) -> io::Result<()>;
    fn set_dns(&mut self, servers: &[Ipv4Addr]) -> io::Result<()>;
}

/// Records what would have been applied.
#[derive(Debug, Default)]
pub struct RecordingApplier {
    pub address: Option<(Ipv4Addr, Ipv4Addr)>,
    pub routes: Vec<(Ipv4Addr, Ipv4Addr, Ipv4Addr)>,
    pub dns: Vec<Ipv4Addr>,
}

impl ConfigApplier for RecordingApplier {
    fn set_address(&mut self, address: Ipv4Addr, netmask: Ipv4Addr) -> io::Result<()> {
        self.address = Some((address, netmask));
        Ok(())
    }

    fn add_route(&mut self, network: Ipv4Addr, netmask: Ipv4Addr, gateway: Ipv4Addr) -> io::Result<()> {
        self.routes.push((network, netmask, gateway));
        Ok(())
    }

    fn set_dns(&mut self, servers: &[Ipv4Addr]) -> io::Result<()> {
        self.dns = servers.to_vec();
        Ok(())
    }
}

/// Apply a pushed configuration, skipping what the server did not send.
pub fn apply_config(applier: &mut dyn ConfigApplier, config: &PushedConfig) -> io::Result<()> {
    if let (Some(address), Some(netmask)) = (config.address, config.netmask) {
        applier.set_address(address, netmask)?;
    }
    for (network, netmask, gateway) in &config.routes {
        applier.add_route(*network, *netmask, *gateway)?;
    }
    if !config.dns.is_empty() {
        applier.set_dns(&config.dns)?;
    }
    Ok(())
}

/// Runs a program. Injected so the commands a real applier issues can be
/// checked without root.
pub trait CommandRunner {
    fn run(&self, program: &str, args: &[String]) -> io::Result<()>;
}

/// Executes for real.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[String]) -> io::Result<()> {
        let status = std::process::Command::new(program).args(args).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("{program} exited with {status}")))
        }
    }
}

/// Applies a pushed configuration with `ip`, and writes the resolver file.
pub struct LinuxConfigApplier<'a> {
    runner: &'a dyn CommandRunner,
    interface: String,
    resolver_path: String,
}

impl<'a> LinuxConfigApplier<'a> {
    pub fn new(runner: &'a dyn CommandRunner, interface: &str) -> Self {
        Self {
            runner,
            interface: interface.to_string(),
            resolver_path: "/etc/resolv.conf".to_string(),
        }
    }

    /// Point at a different resolver file, for tests and for chroots.
    pub fn with_resolver(mut self, path: &str) -> Self {
        self.resolver_path = path.to_string();
        self
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

impl ConfigApplier for LinuxConfigApplier<'_> {
    fn set_address(&mut self, address: Ipv4Addr, netmask: Ipv4Addr) -> io::Result<()> {
        let prefix = u32::from(netmask).count_ones();
        self.runner.run(
            "ip",
            &args(&[
                "addr",
                "add",
                &format!("{address}/{prefix}"),
                "dev",
                &self.interface,
            ]),
        )?;
        self.runner.run(
            "ip",
            &args(&["link", "set", "up", "dev", &self.interface]),
        )
    }

    fn add_route(&mut self, network: Ipv4Addr, netmask: Ipv4Addr, gateway: Ipv4Addr) -> io::Result<()> {
        let prefix = u32::from(netmask).count_ones();
        self.runner.run(
            "ip",
            &args(&[
                "route",
                "add",
                &format!("{network}/{prefix}"),
                "via",
                &gateway.to_string(),
                "dev",
                &self.interface,
            ]),
        )
    }

    fn set_dns(&mut self, servers: &[Ipv4Addr]) -> io::Result<()> {
        let body: String = servers
            .iter()
            .map(|s| format!("nameserver {s}\n"))
            .collect();
        std::fs::write(&self.resolver_path, body)
    }
}
