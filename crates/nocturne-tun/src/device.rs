//! Platform I/O for a TUN file descriptor, plus a scripted device for tests.

use std::collections::VecDeque;
use std::io;
use std::os::fd::RawFd;
use std::time::Duration;

use smoltcp::phy::{ChecksumCapabilities, Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::time::Instant;

/// A packet source and sink: an Android `VpnService` descriptor, a Linux
/// `/dev/net/tun`, or a test double.
pub trait DeviceIo: Send {
    /// Read one IP packet. Returns `Ok(0)` when the descriptor is closed.
    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    /// Write one IP packet.
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()>;
    /// Block until a packet is available or `timeout` elapses.
    fn wait(&mut self, timeout: Duration) -> io::Result<()>;
}

/// A TUN descriptor owned by the caller.
pub struct FdDevice {
    fd: RawFd,
}

impl FdDevice {
    /// Wrap a descriptor that is already in non-blocking mode.
    pub fn new(fd: RawFd) -> Self {
        Self { fd }
    }
}

impl DeviceIo for FdDevice {
    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(0);
            }
            return Err(error);
        }
        Ok(n as usize)
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        let n = unsafe { libc::write(self.fd, packet.as_ptr().cast(), packet.len()) };
        if n < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(());
            }
            return Err(error);
        }
        Ok(())
    }

    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        let mut descriptor = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = timeout.as_millis().min(200) as i32;
        let ready = unsafe { libc::poll(&mut descriptor, 1, millis) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(());
            }
            return Err(error);
        }
        Ok(())
    }
}

/// A device backed by two queues. Tests push raw packets into `rx` and read
/// what the stack produced from `tx`.
pub struct ScriptedDevice {
    pub rx: VecDeque<Vec<u8>>,
    pub tx: Vec<Vec<u8>>,
}

impl ScriptedDevice {
    pub fn new() -> Self {
        Self {
            rx: VecDeque::new(),
            tx: Vec::new(),
        }
    }
}

impl Default for ScriptedDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceIo for ScriptedDevice {
    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.rx.pop_front() {
            Some(packet) => {
                let length = packet.len().min(buf.len());
                buf[..length].copy_from_slice(&packet[..length]);
                Ok(length)
            }
            None => Ok(0),
        }
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.tx.push(packet.to_vec());
        Ok(())
    }

    fn wait(&mut self, _timeout: Duration) -> io::Result<()> {
        Ok(())
    }
}

impl<T: DeviceIo + ?Sized> DeviceIo for &mut T {
    fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_packet(buf)
    }

    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        (**self).write_packet(packet)
    }

    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        (**self).wait(timeout)
    }
}

/// Bridges a [`DeviceIo`] to smoltcp's device traits.
pub struct TunDevice<D: DeviceIo> {
    inner: D,
    rx: VecDeque<Vec<u8>>,
    mtu: usize,
}

impl<D: DeviceIo> TunDevice<D> {
    pub fn new(inner: D, mtu: usize) -> Self {
        Self {
            inner,
            rx: VecDeque::new(),
            mtu,
        }
    }

    /// Block until the descriptor has data or the timeout elapses.
    pub fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        self.inner.wait(timeout)
    }

    /// Packets waiting to be handed to the stack.
    pub fn pending(&self) -> impl Iterator<Item = &[u8]> {
        self.rx.iter().map(|packet| packet.as_slice())
    }

    /// Pull everything the descriptor has available into the rx queue.
    pub fn drain(&mut self) {
        let mut buffer = vec![0u8; self.mtu + 64];
        loop {
            match self.inner.read_packet(&mut buffer) {
                Ok(0) => break,
                Ok(n) => self.rx.push_back(buffer[..n].to_vec()),
                Err(_) => break,
            }
        }
    }
}

pub struct TunRxToken(Vec<u8>);
pub struct TunTxToken<'a, D: DeviceIo>(&'a mut D);

impl RxToken for TunRxToken {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(mut self, f: F) -> R {
        f(&mut self.0)
    }
}

impl<'a, D: DeviceIo> TxToken for TunTxToken<'a, D> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut buffer = vec![0u8; len];
        let result = f(&mut buffer);
        let _ = self.0.write_packet(&buffer);
        result
    }
}

impl<D: DeviceIo> Device for TunDevice<D> {
    type RxToken<'b>
        = TunRxToken
    where
        Self: 'b;
    type TxToken<'b>
        = TunTxToken<'b, D>
    where
        Self: 'b;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let packet = self.rx.pop_front()?;
        let tx = TunTxToken(&mut self.inner);
        Some((TunRxToken(packet), tx))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        Some(TunTxToken(&mut self.inner))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ip;
        caps.max_transmission_unit = self.mtu;
        caps.checksum = ChecksumCapabilities::default();
        caps
    }
}
