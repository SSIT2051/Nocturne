//! Minimal SOCKS5 server front end (no authentication, CONNECT only).
//!
//! This is what applications on the client machine talk to. The front end
//! turns each CONNECT into one relay session. Only the CONNECT command and the
//! "no authentication" method are implemented, which is exactly what a local
//! loopback proxy needs; anything else is refused with the correct reply code.

use std::net::IpAddr;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::TunnelError;

/// A requested destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Hostname or textual IP address.
    pub host: String,
    /// Destination port.
    pub port: u16,
}

impl Target {
    /// Build a target.
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    /// `host:port`, with IPv6 literals bracketed.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

const REPLY_SUCCESS: u8 = 0x00;
const REPLY_GENERAL_FAILURE: u8 = 0x01;
const REPLY_HOST_UNREACHABLE: u8 = 0x04;
const REPLY_COMMAND_UNSUPPORTED: u8 = 0x07;
const REPLY_ADDRESS_UNSUPPORTED: u8 = 0x08;

/// Perform the SOCKS5 greeting and read the CONNECT request.
pub async fn handshake<S>(stream: &mut S) -> Result<Target, TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).await?;
    if head[0] != 0x05 {
        return Err(TunnelError::Protocol("unsupported SOCKS version"));
    }
    let mut methods = vec![0u8; head[1] as usize];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0x00) {
        stream.write_all(&[0x05, 0xFF]).await?;
        stream.flush().await?;
        return Err(TunnelError::Protocol(
            "client offered no supported auth method",
        ));
    }
    stream.write_all(&[0x05, 0x00]).await?;
    stream.flush().await?;

    let mut request = [0u8; 4];
    stream.read_exact(&mut request).await?;
    if request[0] != 0x05 {
        return Err(TunnelError::Protocol("unsupported SOCKS version"));
    }
    if request[1] != 0x01 {
        reply(stream, REPLY_COMMAND_UNSUPPORTED).await?;
        return Err(TunnelError::Protocol("only CONNECT is supported"));
    }

    let host = match request[3] {
        0x01 => {
            let mut ip = [0u8; 4];
            stream.read_exact(&mut ip).await?;
            IpAddr::from(ip).to_string()
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut name = vec![0u8; len[0] as usize];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name)
                .map_err(|_| TunnelError::Protocol("destination name is not valid UTF-8"))?
        }
        0x04 => {
            let mut ip = [0u8; 16];
            stream.read_exact(&mut ip).await?;
            IpAddr::from(ip).to_string()
        }
        _ => {
            reply(stream, REPLY_ADDRESS_UNSUPPORTED).await?;
            return Err(TunnelError::Protocol("unsupported address type"));
        }
    };

    let mut port = [0u8; 2];
    stream.read_exact(&mut port).await?;
    if host.is_empty() {
        reply(stream, REPLY_HOST_UNREACHABLE).await?;
        return Err(TunnelError::Protocol("empty destination"));
    }
    Ok(Target {
        host,
        port: u16::from_be_bytes(port),
    })
}

/// Send a success reply.
pub async fn reply_ok<S>(stream: &mut S) -> Result<(), TunnelError>
where
    S: AsyncWrite + Unpin,
{
    reply(stream, REPLY_SUCCESS).await
}

/// Send a failure reply with the given SOCKS5 reply code.
pub async fn reply_error<S>(stream: &mut S, code: u8) -> Result<(), TunnelError>
where
    S: AsyncWrite + Unpin,
{
    reply(stream, code).await
}

async fn reply<S>(stream: &mut S, code: u8) -> Result<(), TunnelError>
where
    S: AsyncWrite + Unpin,
{
    // BND.ADDR 0.0.0.0:0 — the front end does not expose a bound address.
    stream
        .write_all(&[0x05, code, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    stream.flush().await?;
    Ok(())
}

/// Reply code for a general relay failure.
pub const GENERAL_FAILURE: u8 = REPLY_GENERAL_FAILURE;
/// Reply code for an unreachable destination.
pub const HOST_UNREACHABLE: u8 = REPLY_HOST_UNREACHABLE;
/// Reply code for an address family the front end refuses.
pub const ADDRESS_UNSUPPORTED: u8 = REPLY_ADDRESS_UNSUPPORTED;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn parses_ipv4_connect() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let server = tokio::spawn(async move { handshake(&mut a).await });
        b.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        b.write_all(&[0x05, 0x01, 0x00, 0x01, 93, 184, 216, 34, 0x01, 0xBB])
            .await
            .unwrap();
        let mut buf = [0u8; 2];
        b.read_exact(&mut buf).await.unwrap();
        assert_eq!(buf, [0x05, 0x00]);
        let target = server.await.unwrap().unwrap();
        assert_eq!(target, Target::new("93.184.216.34", 443));
    }

    #[tokio::test]
    async fn parses_domain_connect() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let server = tokio::spawn(async move { handshake(&mut a).await });
        b.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let host = b"example.com";
        let mut req = vec![0x05, 0x01, 0x00, 0x03, host.len() as u8];
        req.extend_from_slice(host);
        req.extend_from_slice(&8080u16.to_be_bytes());
        b.write_all(&req).await.unwrap();
        let mut buf = [0u8; 2];
        b.read_exact(&mut buf).await.unwrap();
        let target = server.await.unwrap().unwrap();
        assert_eq!(target, Target::new("example.com", 8080));
    }

    #[tokio::test]
    async fn rejects_missing_no_auth_method() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let server = tokio::spawn(async move { handshake(&mut a).await });
        b.write_all(&[0x05, 0x01, 0x02]).await.unwrap();
        let mut buf = [0u8; 2];
        b.read_exact(&mut buf).await.unwrap();
        assert_eq!(buf, [0x05, 0xFF]);
        assert!(server.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn rejects_non_connect_command() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let server = tokio::spawn(async move { handshake(&mut a).await });
        b.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        b.write_all(&[0x05, 0x02, 0x00, 0x01, 1, 1, 1, 1, 0, 80])
            .await
            .unwrap();
        let mut greeting = [0u8; 2];
        b.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [0x05, 0x00]);
        let mut buf = [0u8; 10];
        b.read_exact(&mut buf).await.unwrap();
        assert_eq!(buf[1], REPLY_COMMAND_UNSUPPORTED);
        assert!(server.await.unwrap().is_err());
    }

    #[test]
    fn authority_brackets_ipv6() {
        assert_eq!(
            Target::new("2001:db8::1", 443).authority(),
            "[2001:db8::1]:443"
        );
        assert_eq!(
            Target::new("example.com", 443).authority(),
            "example.com:443"
        );
    }
}
