//! Client side: local SOCKS5 listener that forwards through a relay.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use nocturne_crypto::{Identity, StaticKey};
use nocturne_wire::ClientConfig as WireClientConfig;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::error::TunnelError;
use crate::socks5;
use nocturne_crypto::receipt::Receipt;

/// Client configuration.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Client identity, used to sign receipts.
    pub identity: Identity,
    /// Client X25519 static key.
    pub static_key: StaticKey,
    /// Pinned relay X25519 static key.
    pub relay_static: [u8; 32],
    /// Pinned relay Ed25519 identity.
    pub relay_identity: [u8; 32],
    /// Relay TCP address.
    pub relay_addr: SocketAddr,
    /// Timeout for connecting and handshaking.
    pub handshake_timeout: Duration,
    /// Timeout for the receipt exchange.
    pub receipt_timeout: Duration,
}

impl ClientConfig {
    pub(crate) fn wire_config(&self) -> WireClientConfig {
        WireClientConfig {
            identity: self.identity.clone(),
            static_key: self.static_key.clone(),
            relay_static: self.relay_static,
            relay_identity: self.relay_identity,
        }
    }
}

/// Serve one accepted SOCKS5 connection.
///
/// The SOCKS client is answered as soon as the relay confirms the destination,
/// so application level errors (DNS failure, refused connection) are reported
/// through the SOCKS reply rather than as a bare disconnect.
pub async fn proxy_one(
    cfg: &ClientConfig,
    mut socks: TcpStream,
) -> Result<Option<Receipt>, TunnelError> {
    let target = socks5::handshake(&mut socks).await?;

    let relay = match timeout(cfg.handshake_timeout, TcpStream::connect(cfg.relay_addr)).await {
        Ok(Ok(tcp)) => tcp,
        Ok(Err(e)) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(TunnelError::Io(e));
        }
        Err(_) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(TunnelError::Timeout);
        }
    };

    let session = match crate::session::Session::open(cfg, relay, &target.host, target.port).await {
        Ok(session) => session,
        Err(e) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(e);
        }
    };

    socks5::reply_ok(&mut socks).await?;

    let (mut app_read, mut app_write) = socks.into_split();
    session.pump(&mut app_read, &mut app_write).await
}

/// Accept SOCKS5 connections forever, forwarding completed receipts to
/// `receipts`.
pub async fn serve_socks(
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
                Err(e) => tracing::debug!(%peer, error = %e, "tunnel session failed"),
            }
        });
    }
}
