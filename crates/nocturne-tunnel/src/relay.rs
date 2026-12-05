//! Exit relay session handling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use nocturne_crypto::{Identity, StaticKey};
use nocturne_wire::SecureStream;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::error::TunnelError;
use crate::frame::{channel, recv_frame, send_frame, TunnelFrame};
use crate::net::resolve_target;
use crate::socks5::Target;
use nocturne_crypto::receipt::{Receipt, RECEIPT_VERSION};

/// Decides whether a presented token may use the relay.
///
/// The relay does not know what a token means; the node does. Keeping this a
/// trait lets the binary plug in an RPC call while the tunnel crate stays free
/// of HTTP.
pub trait TokenVerifier: std::fmt::Debug + Send + Sync {
    /// `true` when the token is valid and the account behind it has credit.
    fn verify(&self, token: &str) -> bool;

    /// Verify a token presented by a specific peer.
    ///
    /// A verifier that binds tokens to an identity overrides this; the
    /// default keeps the older bearer semantics so unbound deployments
    /// keep working while clients migrate.
    fn verify_for(&self, token: &str, _peer: [u8; 32]) -> bool {
        self.verify(token)
    }
}

/// Relay behaviour and pricing.
#[derive(Debug, Clone)]
pub struct RelayConfig {
    /// Relay identity, used to sign receipts.
    pub identity: Identity,
    /// Relay X25519 static key used in the handshake.
    pub static_key: StaticKey,
    /// Price in the smallest token unit per mebibyte.
    pub price_per_mb: u64,
    /// Current billing epoch.
    pub epoch: u64,
    /// Allow dialling private addresses. Off by default to prevent SSRF.
    pub allow_private_targets: bool,
    /// Optional cap on bytes per session. `0` means unlimited.
    pub max_session_bytes: u64,
    /// Timeout for the destination dial.
    pub connect_timeout: Duration,
    /// Timeout for the receipt countersignature.
    pub receipt_timeout: Duration,
    /// When set, a session must present a token this accepts before the relay
    /// dials anything.
    pub authorize: Option<std::sync::Arc<dyn TokenVerifier>>,
}

impl RelayConfig {
    /// Sensible defaults for a public relay.
    pub fn new(identity: Identity, static_key: StaticKey, price_per_mb: u64) -> Self {
        Self {
            identity,
            static_key,
            price_per_mb,
            epoch: 0,
            allow_private_targets: false,
            max_session_bytes: 0,
            connect_timeout: Duration::from_secs(10),
            receipt_timeout: Duration::from_secs(10),
            authorize: None,
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Serve one already-authenticated tunnel session.
///
/// Returns the receipt for the session, or `None` when the client disappeared
/// before the receipt could be exchanged.
pub async fn serve_session<S>(
    secure: SecureStream<S>,
    cfg: &RelayConfig,
) -> Result<Option<Receipt>, TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let session = secure.session().clone();
    let (mut sink, mut source) = channel(secure).split();

    if let Some(verifier) = cfg.authorize.clone() {
        let token = match timeout(cfg.connect_timeout, recv_frame(&mut source)).await {
            Ok(Ok(Some(TunnelFrame::Auth { token }))) => token,
            Ok(Ok(_)) => {
                let _ = send_frame(
                    &mut sink,
                    &TunnelFrame::Error {
                        code: 2,
                        message: "authentication required".into(),
                    },
                )
                .await;
                return Err(TunnelError::Protocol("authentication required"));
            }
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(TunnelError::Timeout),
        };
        if !verifier.verify_for(&token, session.peer_identity) {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: 2,
                    message: "token rejected".into(),
                },
            )
            .await;
            return Err(TunnelError::Protocol("token rejected"));
        }
    }

    let target = match timeout(cfg.connect_timeout, recv_frame(&mut source)).await {
        Ok(Ok(Some(TunnelFrame::Connect { host, port }))) => Target::new(host, port),
        Ok(Ok(Some(_))) => {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: 1,
                    message: "expected a connect request".into(),
                },
            )
            .await;
            return Err(TunnelError::Protocol("expected a connect request"));
        }
        Ok(Ok(None)) => return Ok(None),
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(TunnelError::Timeout),
    };

    let addr = match resolve_target(&target, cfg.allow_private_targets).await {
        Ok(addr) => addr,
        Err(e) => {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: crate::socks5::HOST_UNREACHABLE,
                    message: e.to_string(),
                },
            )
            .await;
            return Err(e);
        }
    };

    let target_stream = match timeout(cfg.connect_timeout, TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: crate::socks5::HOST_UNREACHABLE,
                    message: e.to_string(),
                },
            )
            .await;
            return Err(TunnelError::Io(e));
        }
        Err(_) => {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: crate::socks5::HOST_UNREACHABLE,
                    message: "connect timed out".into(),
                },
            )
            .await;
            return Err(TunnelError::Timeout);
        }
    };
    send_frame(&mut sink, &TunnelFrame::Ok).await?;

    let (mut target_read, mut target_write) = target_stream.into_split();
    let mut buf = vec![0u8; 16 * 1024];
    let mut bytes_to_client: u64 = 0;
    let mut bytes_from_client: u64 = 0;
    let mut client_open = true;
    let mut target_open = true;
    let mut client_gone = false;

    while client_open || target_open {
        tokio::select! {
            read = target_read.read(&mut buf), if target_open => {
                let n = read?;
                if n == 0 {
                    target_open = false;
                    send_frame(&mut sink, &TunnelFrame::Eof).await?;
                } else {
                    bytes_to_client = bytes_to_client.saturating_add(n as u64);
                    send_frame(&mut sink, &TunnelFrame::Data(buf[..n].to_vec())).await?;
                }
            }
            frame = recv_frame(&mut source), if client_open => {
                match frame? {
                    Some(TunnelFrame::Data(data)) => {
                        bytes_from_client = bytes_from_client.saturating_add(data.len() as u64);
                        target_write.write_all(&data).await?;
                    }
                    Some(TunnelFrame::Eof) => {
                        client_open = false;
                        target_write.shutdown().await?;
                    }
                    Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                    None => {
                        client_open = false;
                        client_gone = true;
                    }
                }
            }
        }

        if cfg.max_session_bytes != 0
            && bytes_from_client.saturating_add(bytes_to_client) >= cfg.max_session_bytes
        {
            break;
        }
    }
    let _ = target_write.shutdown().await;

    if client_gone {
        return Ok(None);
    }

    let mut receipt = Receipt {
        version: RECEIPT_VERSION,
        relay: cfg.identity.address(),
        client: session.peer_address,
        relay_pubkey: cfg.identity.public_key(),
        client_pubkey: session.peer_identity,
        session_id: session.session_id,
        epoch: cfg.epoch,
        bytes_up: bytes_from_client,
        bytes_down: bytes_to_client,
        price_per_mb: cfg.price_per_mb,
        issued_at: unix_now(),
        relay_sig: [0u8; 64],
        client_sig: [0u8; 64],
    };
    receipt.sign_relay(&cfg.identity);
    send_frame(&mut sink, &TunnelFrame::Receipt(Box::new(receipt.clone()))).await?;

    match timeout(cfg.receipt_timeout, recv_frame(&mut source)).await {
        Ok(Ok(Some(TunnelFrame::ReceiptAck { signature }))) => {
            receipt.client_sig = signature;
            if let Err(e) = receipt.verify_client() {
                return Err(TunnelError::Receipt(e));
            }
        }
        _ => {
            tracing::warn!(
                client = %receipt.client,
                "client did not countersign the receipt"
            );
        }
    }
    Ok(Some(receipt))
}

/// Counters a client app shows while it is serving as a relay.
#[derive(Debug, Default)]
pub struct RelayStats {
    /// Sessions that completed with a receipt.
    pub sessions: AtomicU64,
    /// Handshakes or sessions that failed.
    pub failed: AtomicU64,
    /// Bytes forwarded in both directions.
    pub bytes: AtomicU64,
    /// Smallest-unit token value earned, at the configured price.
    pub earned: AtomicU64,
}

/// A consistent read of [`RelayStats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RelaySnapshot {
    pub sessions: u64,
    pub failed: u64,
    pub bytes: u64,
    pub earned: u64,
}

impl RelayStats {
    pub fn snapshot(&self) -> RelaySnapshot {
        RelaySnapshot {
            sessions: self.sessions.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            earned: self.earned.load(Ordering::Relaxed),
        }
    }

    fn record(&self, receipt: &Receipt, price_per_mb: u64) {
        let bytes = receipt.total_bytes();
        self.sessions.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        let earned = receipt.amount().max(bytes.saturating_mul(price_per_mb) / 1_048_576);
        self.earned.fetch_add(earned, Ordering::Relaxed);
    }
}

/// Serve other clients while this machine is not using the tunnel.
///
/// This is the same accept loop the standalone relay runs, minus the claim
/// submission: receipts go to `receipts` so the caller can settle them, and
/// counters go to `stats` so the interface can show what the machine earned.
/// The listener is opened by the caller, so the address stays under its control.
pub async fn serve_relay(
    listener: tokio::net::TcpListener,
    cfg: std::sync::Arc<RelayConfig>,
    stats: std::sync::Arc<RelayStats>,
    receipts: tokio::sync::mpsc::Sender<Receipt>,
) -> std::io::Result<()> {
    let server_config = std::sync::Arc::new(nocturne_wire::ServerConfig {
        identity: cfg.identity.clone(),
        static_key: cfg.static_key.clone(),
    });

    loop {
        let (socket, peer) = listener.accept().await?;
        let cfg = cfg.clone();
        let stats = stats.clone();
        let receipts = receipts.clone();
        let server_config = server_config.clone();

        tokio::spawn(async move {
            let mut replay = nocturne_wire::ReplayCache::new(600);
            let secure = match SecureStream::accept(socket, &server_config, &mut replay).await {
                Ok(secure) => secure,
                Err(e) => {
                    stats.failed.fetch_add(1, Ordering::Relaxed);
                    tracing::debug!(%peer, error = %e, "relay handshake failed");
                    return;
                }
            };

            match serve_session(secure, &cfg).await {
                Ok(Some(receipt)) => {
                    stats.record(&receipt, cfg.price_per_mb);
                    let _ = receipts.send(receipt).await;
                }
                Ok(None) => {}
                Err(e) => {
                    stats.failed.fetch_add(1, Ordering::Relaxed);
                    tracing::debug!(%peer, error = %e, "relay session failed");
                }
            }
        });
    }
}
