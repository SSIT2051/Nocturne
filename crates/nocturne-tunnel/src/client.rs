//! Client side: local SOCKS5 listener that forwards through a relay.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use nocturne_crypto::{Identity, StaticKey};
use nocturne_wire::{ClientConfig as WireClientConfig, SecureStream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::error::TunnelError;
use crate::frame::{channel, recv_frame, send_frame, TunnelFrame};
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
    fn wire_config(&self) -> WireClientConfig {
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

    let tcp = match timeout(cfg.handshake_timeout, TcpStream::connect(cfg.relay_addr)).await {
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

    let secure = match timeout(
        cfg.handshake_timeout,
        SecureStream::connect(tcp, cfg.wire_config()),
    )
    .await
    {
        Ok(Ok(secure)) => secure,
        Ok(Err(e)) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(e.into());
        }
        Err(_) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(TunnelError::Timeout);
        }
    };

    let (mut sink, mut source) = channel(secure).split();
    send_frame(
        &mut sink,
        &TunnelFrame::Connect {
            host: target.host.clone(),
            port: target.port,
        },
    )
    .await?;

    match recv_frame(&mut source).await? {
        Some(TunnelFrame::Ok) => {}
        Some(TunnelFrame::Error { message, .. }) => {
            let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
            return Err(TunnelError::Rejected(message));
        }
        Some(_) => return Err(TunnelError::Protocol("expected a connect reply")),
        None => return Err(TunnelError::Protocol("relay closed during connect")),
    }
    socks5::reply_ok(&mut socks).await?;

    let (mut app_read, mut app_write) = socks.into_split();
    let mut buf = vec![0u8; 16 * 1024];
    let mut app_open = true;
    let mut relay_open = true;
    let mut relay_gone = false;

    while app_open || relay_open {
        tokio::select! {
            read = app_read.read(&mut buf), if app_open => {
                let n = read?;
                if n == 0 {
                    app_open = false;
                    send_frame(&mut sink, &TunnelFrame::Eof).await?;
                } else {
                    send_frame(&mut sink, &TunnelFrame::Data(buf[..n].to_vec())).await?;
                }
            }
            frame = recv_frame(&mut source), if relay_open => {
                match frame? {
                    Some(TunnelFrame::Data(data)) => app_write.write_all(&data).await?,
                    Some(TunnelFrame::Eof) => {
                        relay_open = false;
                        app_write.shutdown().await?;
                    }
                    None => {
                        relay_open = false;
                        relay_gone = true;
                    }
                    Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                }
            }
        }
    }
    let _ = app_write.shutdown().await;

    if relay_gone {
        return Ok(None);
    }

    match timeout(cfg.receipt_timeout, recv_frame(&mut source)).await {
        Ok(Ok(Some(TunnelFrame::Receipt(receipt)))) => {
            let mut receipt = *receipt;
            receipt.verify_relay().map_err(TunnelError::Receipt)?;
            if receipt.client != cfg.identity.address() {
                return Err(TunnelError::Receipt(
                    "receipt is addressed to a different client".into(),
                ));
            }
            receipt.client_sig = cfg.identity.sign_bytes(&receipt.signing_message());
            receipt.verify_client().map_err(TunnelError::Receipt)?;
            send_frame(
                &mut sink,
                &TunnelFrame::ReceiptAck {
                    signature: receipt.client_sig,
                },
            )
            .await?;
            Ok(Some(receipt))
        }
        _ => Ok(None),
    }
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
