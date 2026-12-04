//! Exit relay session handling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use nocturne_crypto::{expected_amount, Identity, PaymentVoucher, StaticKey, VoucherAck};
use nocturne_wire::{ReplayCache, SecureStream};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::time::timeout;

use crate::client::ClientConfig;
use crate::error::TunnelError;
use crate::frame::{channel, recv_frame, send_frame, Channel, TunnelFrame};
use crate::net::resolve_target;
use crate::session::Session;
use crate::socks5::Target;
use nocturne_crypto::receipt::{Receipt, RECEIPT_VERSION};

/// Default ports a public relay may dial. Override per operator.
pub const DEFAULT_ALLOWED_PORTS: &[u16] = &[53, 80, 443, 853];
/// Unpaid bytes after which an escrow relay stops carrying traffic.
pub const DEFAULT_MAX_UNPAID_BYTES: u64 = 6 * 1_048_576;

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
    /// Ports the relay may dial. `None` allows any port.
    pub allowed_ports: Option<Vec<u16>>,
    /// Optional cap on bytes per session. `0` means unlimited.
    pub max_session_bytes: u64,
    /// Require a client-signed voucher (paid / Tier-2 mode).
    pub require_voucher: bool,
    /// Close the session when the client is this many bytes behind on vouchers.
    pub max_unpaid_bytes: u64,
    /// Shared handshake replay cache.
    pub replay: Arc<Mutex<ReplayCache>>,
    /// Timeout for the destination dial.
    pub connect_timeout: Duration,
    /// Timeout for the receipt countersignature.
    pub receipt_timeout: Duration,
    /// Optional second relay. When set, this relay forwards the session to it
    /// instead of dialling the destination directly.
    pub upstream: Option<UpstreamConfig>,
}

/// A second relay in a two-proxy path.
#[derive(Debug, Clone, Copy)]
pub struct UpstreamConfig {
    /// Exit relay TCP address.
    pub addr: std::net::SocketAddr,
    /// Exit relay Ed25519 identity to pin.
    pub identity_key: [u8; 32],
    /// Exit relay X25519 static key to pin.
    pub static_key: [u8; 32],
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
            allowed_ports: Some(DEFAULT_ALLOWED_PORTS.to_vec()),
            max_session_bytes: 0,
            require_voucher: false,
            max_unpaid_bytes: DEFAULT_MAX_UNPAID_BYTES,
            replay: shared_replay(),
            connect_timeout: Duration::from_secs(10),
            receipt_timeout: Duration::from_secs(10),
            upstream: None,
        }
    }

    /// Use a caller-provided replay cache instead of the process-wide one.
    pub fn with_replay(mut self, replay: Arc<Mutex<ReplayCache>>) -> Self {
        self.replay = replay;
        self
    }

    /// Forward sessions through a second relay.
    pub fn with_upstream(mut self, upstream: UpstreamConfig) -> Self {
        self.upstream = Some(upstream);
        self
    }
}

/// Process-wide handshake replay cache.
///
/// Every relay listener in the process (standalone node, desktop host and
/// mobile host) shares this cache, so a handshake nonce accepted on one
/// listener cannot be replayed on another.
pub fn shared_replay() -> Arc<Mutex<ReplayCache>> {
    static CACHE: OnceLock<Arc<Mutex<ReplayCache>>> = OnceLock::new();
    CACHE
        .get_or_init(|| Arc::new(Mutex::new(ReplayCache::new(600))))
        .clone()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// What a finished session produced. A free session returns a receipt; a paid
/// session also returns the latest cumulative voucher the client signed.
#[derive(Debug, Clone)]
pub struct Settlement {
    /// Bandwidth receipt, when the client stayed long enough to exchange one.
    pub receipt: Option<Receipt>,
    /// Latest voucher, when the session ran in escrow mode.
    pub voucher: Option<PaymentVoucher>,
}

impl Settlement {
    /// Total metered bytes, preferring the voucher when both are present.
    pub fn total_bytes(&self) -> u64 {
        self.voucher
            .as_ref()
            .map(|v| v.total_bytes())
            .or_else(|| self.receipt.as_ref().map(|r| r.total_bytes()))
            .unwrap_or(0)
    }
}

/// Serve one already-authenticated tunnel session.
pub async fn serve_session<S>(
    secure: SecureStream<S>,
    cfg: &RelayConfig,
) -> Result<Settlement, TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let session = secure.session().clone();
    let (mut sink, mut source) = channel(secure).split();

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
        Ok(Ok(None)) => {
            return Ok(Settlement {
                receipt: None,
                voucher: None,
            })
        }
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err(TunnelError::Timeout),
    };

    if let Some(upstream) = cfg.upstream {
        return serve_chained(&mut sink, &mut source, cfg, upstream, target, session).await;
    }

    if let Some(ports) = &cfg.allowed_ports {
        if !ports.contains(&target.port) {
            let message = format!("port {} is not in the relay allowlist", target.port);
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: crate::socks5::ADDRESS_UNSUPPORTED,
                    message: message.clone(),
                },
            )
            .await;
            return Err(TunnelError::Forbidden(message));
        }
    }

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
    let mut latest_voucher: Option<PaymentVoucher> = None;
    let mut last_voucher_bytes: u64 = 0;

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
                    Some(TunnelFrame::Voucher(voucher)) => {
                        let voucher = *voucher;
                        verify_voucher(&voucher, cfg, bytes_from_client, bytes_to_client, latest_voucher.as_ref())?;
                        let mut ack = VoucherAck {
                            channel_id: voucher.channel_id,
                            seq: voucher.seq,
                            voucher_id: voucher.id(),
                            relay: cfg.identity.address(),
                            relay_pubkey: cfg.identity.public_key(),
                            relay_sig: [0u8; 64],
                        };
                        ack.sign_relay(&cfg.identity);
                        last_voucher_bytes = voucher.total_bytes();
                        latest_voucher = Some(voucher);
                        send_frame(&mut sink, &TunnelFrame::VoucherAck(Box::new(ack))).await?;
                    }
                    Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                    None => {
                        client_open = false;
                        client_gone = true;
                    }
                }
            }
        }

        if cfg.require_voucher
            && bytes_from_client
                .saturating_add(bytes_to_client)
                .saturating_sub(last_voucher_bytes)
                > cfg.max_unpaid_bytes
        {
            let _ = send_frame(
                &mut sink,
                &TunnelFrame::Error {
                    code: 1,
                    message: "payment voucher is overdue".into(),
                },
            )
            .await;
            break;
        }

        if cfg.max_session_bytes != 0
            && bytes_from_client.saturating_add(bytes_to_client) >= cfg.max_session_bytes
        {
            break;
        }
    }
    let _ = target_write.shutdown().await;

    // The client sends its final cumulative voucher just after Eof, and the
    // Eof branch stops the data loop. Drain that last voucher before the
    // receipt exchange so escrow channels can settle the full session.
    if !client_gone && (cfg.require_voucher || latest_voucher.is_some()) {
        for _ in 0..4 {
            match timeout(Duration::from_millis(250), recv_frame(&mut source)).await {
                Ok(Ok(Some(TunnelFrame::Voucher(voucher)))) => {
                    let voucher = *voucher;
                    verify_voucher(
                        &voucher,
                        cfg,
                        bytes_from_client,
                        bytes_to_client,
                        latest_voucher.as_ref(),
                    )?;
                    latest_voucher = Some(voucher);
                    break;
                }
                Ok(Ok(Some(TunnelFrame::Eof))) => continue,
                _ => break,
            }
        }
    }

    if client_gone {
        return Ok(Settlement {
            receipt: None,
            voucher: latest_voucher,
        });
    }

    if cfg.require_voucher && latest_voucher.is_none() {
        return Err(TunnelError::Voucher(
            "client did not present a payment voucher".into(),
        ));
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
    Ok(Settlement {
        receipt: Some(receipt),
        voucher: latest_voucher,
    })
}

/// Forward an authenticated session through a second relay.
async fn serve_chained<S>(
    sink: &mut futures::stream::SplitSink<Channel<S>, bytes::Bytes>,
    source: &mut futures::stream::SplitStream<Channel<S>>,
    cfg: &RelayConfig,
    upstream: UpstreamConfig,
    target: Target,
    client_session: nocturne_wire::Session,
) -> Result<Settlement, TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let upstream_cfg = ClientConfig {
        identity: cfg.identity.clone(),
        static_key: cfg.static_key.clone(),
        relay_static: upstream.static_key,
        relay_identity: upstream.identity_key,
        relay_addr: upstream.addr,
        handshake_timeout: cfg.connect_timeout,
        receipt_timeout: cfg.receipt_timeout,
        relay_price_per_mb: None,
        channel: None,
    };
    let tcp = timeout(cfg.connect_timeout, TcpStream::connect(upstream.addr))
        .await
        .map_err(|_| TunnelError::Timeout)??;
    let upstream_session = Session::open(&upstream_cfg, tcp, &target.host, target.port).await?;
    send_frame(sink, &TunnelFrame::Ok).await?;

    let (mut from_client, mut to_upstream) = tokio::io::duplex(64 * 1024);
    let (mut from_upstream, mut to_client) = tokio::io::duplex(64 * 1024);
    let pump = tokio::spawn(async move {
        upstream_session
            .pump(&mut from_client, &mut to_client)
            .await
    });

    let mut buf = vec![0u8; 16 * 1024];
    let mut client_open = true;
    let mut upstream_open = true;
    let mut bytes_up = 0u64;
    let mut bytes_down = 0u64;
    while client_open || upstream_open {
        tokio::select! {
            frame = recv_frame(source), if client_open => {
                match frame? {
                    Some(TunnelFrame::Data(data)) => {
                        bytes_up = bytes_up.saturating_add(data.len() as u64);
                        to_upstream.write_all(&data).await?;
                    }
                    Some(TunnelFrame::Eof) => {
                        client_open = false;
                        to_upstream.shutdown().await?;
                    }
                    Some(TunnelFrame::Voucher(_)) => {
                        return Err(TunnelError::Voucher(
                            "chained relays do not accept client vouchers".into(),
                        ));
                    }
                    Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                    None => client_open = false,
                }
            }
            read = from_upstream.read(&mut buf), if upstream_open => {
                let n = read?;
                if n == 0 {
                    upstream_open = false;
                    send_frame(sink, &TunnelFrame::Eof).await?;
                } else {
                    bytes_down = bytes_down.saturating_add(n as u64);
                    send_frame(sink, &TunnelFrame::Data(buf[..n].to_vec())).await?;
                }
            }
        }
    }
    let _ = to_upstream.shutdown().await;
    let _ = pump.await;

    let mut receipt = Receipt {
        version: RECEIPT_VERSION,
        relay: cfg.identity.address(),
        client: client_session.peer_address,
        relay_pubkey: cfg.identity.public_key(),
        client_pubkey: client_session.peer_identity,
        session_id: client_session.session_id,
        epoch: cfg.epoch,
        bytes_up,
        bytes_down,
        price_per_mb: cfg.price_per_mb,
        issued_at: unix_now(),
        relay_sig: [0u8; 64],
        client_sig: [0u8; 64],
    };
    receipt.sign_relay(&cfg.identity);
    send_frame(sink, &TunnelFrame::Receipt(Box::new(receipt.clone()))).await?;
    if let Ok(Ok(Some(TunnelFrame::ReceiptAck { signature }))) =
        timeout(cfg.receipt_timeout, recv_frame(source)).await
    {
        receipt.client_sig = signature;
        let _ = receipt.verify_client();
    }
    Ok(Settlement {
        receipt: Some(receipt),
        voucher: None,
    })
}

fn verify_voucher(
    voucher: &PaymentVoucher,
    cfg: &RelayConfig,
    bytes_from_client: u64,
    bytes_to_client: u64,
    previous: Option<&PaymentVoucher>,
) -> Result<(), TunnelError> {
    voucher
        .validate(cfg.price_per_mb)
        .map_err(TunnelError::Voucher)?;
    if voucher.relay != cfg.identity.address() {
        return Err(TunnelError::Voucher(
            "voucher names a different relay".into(),
        ));
    }
    if voucher.epoch.abs_diff(cfg.epoch) > 1 {
        return Err(TunnelError::Voucher(
            "voucher epoch is outside the settlement window".into(),
        ));
    }
    if let Some(previous) = previous {
        if voucher.seq <= previous.seq {
            return Err(TunnelError::Voucher(
                "voucher sequence must increase".into(),
            ));
        }
        if voucher.amount < previous.amount {
            return Err(TunnelError::Voucher(
                "voucher amount must not decrease".into(),
            ));
        }
    }
    let total = bytes_from_client.saturating_add(bytes_to_client);
    let tolerance = (total / 50).max(64 * 1024);
    if voucher.total_bytes().abs_diff(total) > tolerance {
        return Err(TunnelError::Voucher(format!(
            "voucher claims {} bytes but the relay carried {}",
            voucher.total_bytes(),
            total
        )));
    }
    let expected = expected_amount(voucher.total_bytes(), cfg.price_per_mb);
    if voucher.amount != expected {
        return Err(TunnelError::Voucher(
            "voucher amount does not match the relay price".into(),
        ));
    }
    Ok(())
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

    fn record(&self, settlement: &Settlement, price_per_mb: u64) {
        let bytes = settlement.total_bytes();
        self.sessions.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        let earned = settlement
            .voucher
            .as_ref()
            .map(|v| u64::try_from(v.amount).unwrap_or(u64::MAX))
            .or_else(|| settlement.receipt.as_ref().map(|r| r.amount()))
            .unwrap_or(0)
            .max(bytes.saturating_mul(price_per_mb) / 1_048_576);
        self.earned.fetch_add(earned, Ordering::Relaxed);
    }
}

/// Serve other clients while this machine is not using the tunnel.
pub async fn serve_relay(
    listener: tokio::net::TcpListener,
    cfg: Arc<RelayConfig>,
    stats: Arc<RelayStats>,
    settlements: tokio::sync::mpsc::Sender<Settlement>,
) -> std::io::Result<()> {
    let server_config = Arc::new(nocturne_wire::ServerConfig {
        identity: cfg.identity.clone(),
        static_key: cfg.static_key.clone(),
    });

    loop {
        let (socket, peer) = listener.accept().await?;
        let cfg = cfg.clone();
        let stats = stats.clone();
        let settlements = settlements.clone();
        let server_config = server_config.clone();

        tokio::spawn(async move {
            let secure = {
                let mut replay = cfg.replay.lock().await;
                match SecureStream::accept(socket, &server_config, &mut replay).await {
                    Ok(secure) => secure,
                    Err(e) => {
                        stats.failed.fetch_add(1, Ordering::Relaxed);
                        tracing::debug!(%peer, error = %e, "relay handshake failed");
                        return;
                    }
                }
            };

            match serve_session(secure, &cfg).await {
                Ok(settlement) => {
                    stats.record(&settlement, cfg.price_per_mb);
                    let _ = settlements.send(settlement).await;
                }
                Err(e) => {
                    stats.failed.fetch_add(1, Ordering::Relaxed);
                    tracing::debug!(%peer, error = %e, "relay session failed");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn all_relay_configs_share_one_replay_cache() {
        let a = RelayConfig::new(Identity::generate(), StaticKey::generate(), 1);
        let b = RelayConfig::new(Identity::generate(), StaticKey::generate(), 2);
        assert!(
            Arc::ptr_eq(&a.replay, &b.replay),
            "relay listeners must share the process replay cache"
        );
        let mut cache = a.replay.lock().await;
        let nonce = [7u8; 16];
        assert!(cache.check_and_insert(nonce, 1_000));
        assert!(!cache.check_and_insert(nonce, 1_001));
    }
}

#[cfg(test)]
mod voucher_tests {
    use super::*;
    use nocturne_crypto::{expected_amount, Identity, PaymentVoucher, StaticKey, VOUCHER_VERSION};

    #[tokio::test]
    async fn relay_rejects_a_voucher_that_inflates_the_byte_count() {
        let relay = Identity::generate();
        let client = Identity::generate();
        let cfg = RelayConfig::new(relay.clone(), StaticKey::generate(), 1_000);
        let mut voucher = PaymentVoucher {
            version: VOUCHER_VERSION,
            channel_id: [3u8; 32],
            session_id: [4u8; 32],
            epoch: cfg.epoch,
            seq: 1,
            bytes_up: 2 * 1_048_576,
            bytes_down: 0,
            amount: expected_amount(2 * 1_048_576, 1_000),
            client: client.address(),
            relay: relay.address(),
            client_pubkey: client.public_key(),
            client_sig: [0u8; 64],
        };
        voucher.sign_client(&client);
        let err = verify_voucher(&voucher, &cfg, 0, 0, None).unwrap_err();
        assert!(
            matches!(err, TunnelError::Voucher(_)),
            "relay must reject an inflated voucher, got {err:?}"
        );
    }
}
