//! A blocking SOCKS5 client, used by the per-flow threads.
//!
//! The local front end speaks SOCKS5 without authentication, so this is the
//! short form: greet, request a `CONNECT`, read the reply.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where a flow wants to go.
#[derive(Debug, Clone)]
pub struct SocksTarget {
    pub host: String,
    pub port: u16,
}

/// Open a tunnel to `target` through the local SOCKS front end.
pub fn connect(socks: SocketAddr, target: &SocksTarget) -> io::Result<TcpStream> {
    let mut stream = TcpStream::connect_timeout(&socks, CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_nodelay(true)?;

    stream.write_all(&[0x05, 0x01, 0x00])?;
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting)?;
    if greeting != [0x05, 0x00] {
        return Err(io::Error::other(
            "socks: no acceptable authentication method",
        ));
    }

    let mut request = Vec::with_capacity(7 + target.host.len());
    request.extend_from_slice(&[0x05, 0x01, 0x00]);
    match target.host.parse::<std::net::Ipv4Addr>() {
        Ok(address) => {
            request.push(0x01);
            request.extend_from_slice(&address.octets());
        }
        Err(_) => {
            let host = target.host.as_bytes();
            let length = u8::try_from(host.len())
                .map_err(|_| io::Error::other("socks: host name too long"))?;
            request.push(0x03);
            request.push(length);
            request.extend_from_slice(host);
        }
    }
    request.extend_from_slice(&target.port.to_be_bytes());
    stream.write_all(&request)?;

    let mut reply = [0u8; 4];
    stream.read_exact(&mut reply)?;
    if reply[0] != 0x05 || reply[1] != 0x00 {
        return Err(io::Error::other(format!(
            "socks: request rejected with code {}",
            reply[1]
        )));
    }
    let skip = match reply[3] {
        0x01 => 4,
        0x04 => 16,
        0x03 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length)?;
            length[0] as usize
        }
        _ => return Err(io::Error::other("socks: unknown address type in reply")),
    };
    let mut discard = vec![0u8; skip + 2];
    stream.read_exact(&mut discard)?;

    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(listener: TcpListener) {
        let (mut socket, _) = listener.accept().unwrap();
        let mut greeting = [0u8; 3];
        socket.read_exact(&mut greeting).unwrap();
        socket.write_all(&[0x05, 0x00]).unwrap();

        let mut header = [0u8; 4];
        socket.read_exact(&mut header).unwrap();
        let mut address = [0u8; 4];
        socket.read_exact(&mut address).unwrap();
        let mut port = [0u8; 2];
        socket.read_exact(&mut port).unwrap();

        socket
            .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
            .unwrap();
        socket.write_all(b"hello").unwrap();
    }

    #[test]
    fn a_connect_request_reaches_the_proxy() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || serve_once(listener));

        let mut stream = connect(
            address,
            &SocksTarget {
                host: "203.0.113.7".into(),
                port: 443,
            },
        )
        .unwrap();
        let mut payload = String::new();
        stream.read_to_string(&mut payload).unwrap();
        assert_eq!(payload, "hello");
    }
}
