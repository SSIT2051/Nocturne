//! DNS over TCP, tunnelled through the local SOCKS front end.

use std::io::{self, Read, Write};
use std::net::SocketAddr;

use crate::socks::{self, SocksTarget};

/// A public resolver that answers DNS over TCP. It is only ever reached
/// through the tunnel, so the relay carries the query, not the local network.
pub const RESOLVER: &str = "1.1.1.1:53";

/// Rewrite a DNS query onto a TCP stream and read the answer back.
pub fn resolve_over_tcp(socks: SocketAddr, query: &[u8]) -> io::Result<Vec<u8>> {
    let mut stream = socks::connect(
        socks,
        &SocksTarget {
            host: "1.1.1.1".into(),
            port: 53,
        },
    )?;
    let length =
        u16::try_from(query.len()).map_err(|_| io::Error::other("dns: query too large"))?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(query)?;

    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let mut answer = vec![0u8; u16::from_be_bytes(header) as usize];
    stream.read_exact(&mut answer)?;
    Ok(answer)
}
