//! HTTP proxy front end.
//!
//! Browsers speak `CONNECT` for HTTPS, and some only understand an HTTP proxy.
//! This listener accepts `CONNECT host:port` and splices the socket into a
//! tunnel, so a browser needs nothing more than a proxy setting.

use std::sync::Arc;

use nocturne_crypto::receipt::Receipt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::client::ClientConfig;
use crate::error::TunnelError;
use crate::session::Session;

/// Largest request head we will buffer. Anything bigger is not a browser.
const MAX_HEAD: usize = 8 * 1024;
/// How long a client has to send its request head.
const HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Handle one accepted connection.
pub async fn proxy_one(
    cfg: &ClientConfig,
    mut client: TcpStream,
) -> Result<Option<Receipt>, TunnelError> {
    let (host, port) = match read_connect_request(&mut client).await {
        Ok(target) => target,
        Err(e) => {
            let _ = respond(&mut client, 400, "Bad Request").await;
            return Err(e);
        }
    };

    let relay = tokio::net::TcpStream::connect(cfg.relay_addr).await?;
    let session = match timeout(
        cfg.handshake_timeout,
        Session::open(cfg, relay, &host, port),
    )
    .await
    {
        Ok(Ok(session)) => session,
        Ok(Err(e)) => {
            let _ = respond(&mut client, 502, "Bad Gateway").await;
            return Err(e);
        }
        Err(_) => {
            let _ = respond(&mut client, 504, "Gateway Timeout").await;
            return Err(TunnelError::Timeout);
        }
    };

    respond(&mut client, 200, "Connection Established").await?;
    let (mut read, mut write) = client.into_split();
    session.pump(&mut read, &mut write).await
}

/// Accept proxy connections forever, forwarding receipts to `receipts`.
pub async fn serve_http(
    listener: TcpListener,
    cfg: Arc<ClientConfig>,
    receipts: mpsc::Sender<Receipt>,
) -> std::io::Result<()> {
    loop {
        let (socket, peer) = listener.accept().await?;
        let cfg = cfg.clone();
        let receipts = receipts.clone();
        tokio::spawn(async move {
            match proxy_one(&cfg, socket).await {
                Ok(Some(receipt)) => {
                    let _ = receipts.send(receipt).await;
                }
                Ok(None) => {}
                Err(e) => tracing::debug!(%peer, error = %e, "http session failed"),
            }
        });
    }
}

async fn respond(stream: &mut TcpStream, code: u16, reason: &str) -> std::io::Result<()> {
    let message = format!("HTTP/1.1 {code} {reason}\r\nProxy-Agent: Nocturne\r\n\r\n");
    stream.write_all(message.as_bytes()).await?;
    stream.flush().await
}

/// Read the request head and pull the target out of a `CONNECT` line.
async fn read_connect_request(stream: &mut TcpStream) -> Result<(String, u16), TunnelError> {
    let mut head = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];

    timeout(HEAD_TIMEOUT, async {
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Err(TunnelError::Protocol("client closed before the request"));
            }
            head.extend_from_slice(&chunk[..n]);
            if head.windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(());
            }
            if head.len() > MAX_HEAD {
                return Err(TunnelError::Protocol("request head too large"));
            }
        }
    })
    .await
    .map_err(|_| TunnelError::Timeout)??;

    let text = String::from_utf8_lossy(&head);
    let mut parts = text.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if !method.eq_ignore_ascii_case("CONNECT") {
        return Err(TunnelError::Protocol(
            "only CONNECT is supported; this proxy does not rewrite plain HTTP",
        ));
    }
    parse_authority(target)
}

/// Split `host:port`, with `[v6]:port` support and a default of 443.
fn parse_authority(target: &str) -> Result<(String, u16), TunnelError> {
    let (host, port) = match target.rsplit_once(':') {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) => (host, port),
            Err(_) => return Err(TunnelError::Protocol("invalid port in CONNECT")),
        },
        None => (target, 443),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(TunnelError::Protocol("missing host in CONNECT"));
    }
    Ok((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::parse_authority;

    #[test]
    fn parses_authorities() {
        assert_eq!(
            parse_authority("example.com:443").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert_eq!(
            parse_authority("example.com").unwrap(),
            ("example.com".to_string(), 443)
        );
        assert_eq!(
            parse_authority("[::1]:8080").unwrap(),
            ("::1".to_string(), 8080)
        );
    }

    #[test]
    fn rejects_an_empty_host() {
        assert!(parse_authority(":443").is_err());
    }
}
