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
use crate::socks5::Target;
use nocturne_crypto::receipt::Receipt;

/// Client configuration.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Client identity, used to sign receipts and vouchers.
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
    /// Price the client pinned from the relay registry. When set, a receipt
    /// that bills at a different price is rejected.
    pub relay_price_per_mb: Option<u64>,
    /// Optional escrow channel. When present the client signs cumulative
    /// vouchers from its own byte counters.
    pub channel: Option<ChannelConfig>,
}

/// Escrow channel parameters for a paid (Tier-2) session.
#[derive(Debug, Clone, Copy)]
pub struct ChannelConfig {
    /// On-chain channel identifier.
    pub channel_id: [u8; 32],
    /// Price per mebibyte pinned from the registry.
    pub price_per_mb: u64,
    /// Billing epoch at the time the session was opened.
    pub epoch: u64,
    /// Send a voucher every this many bytes.
    pub voucher_interval_bytes: u64,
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
    proxy_target(cfg, socks, target).await
}

async fn proxy_target(
    cfg: &ClientConfig,
    mut socks: TcpStream,
    target: Target,
) -> Result<Option<Receipt>, TunnelError> {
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

/// Per-device routing rules the front end applies before it opens a session.
#[derive(Debug, Clone, Default)]
pub struct ClientPolicy {
    /// Host suffixes that skip the relay and go out directly. Split
    /// tunnelling lives here: a bank that blocks VPN exits stays reachable
    /// while everything else stays sealed.
    pub bypass: Vec<String>,
    /// Refuse IPv6 destinations instead of letting them leave unsealed.
    pub block_ipv6: bool,
}

impl ClientPolicy {
    /// Does `host` match one of the bypass entries?
    pub fn bypasses(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.bypass.iter().any(|entry| {
            let entry = entry.trim().trim_start_matches("*.").to_ascii_lowercase();
            !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}")))
        })
    }
}

/// Serve one connection under `policy`, falling back to a direct dial for
/// bypassed hosts.
pub async fn proxy_one_with(
    cfg: &ClientConfig,
    mut socks: TcpStream,
    policy: &ClientPolicy,
) -> Result<Option<Receipt>, TunnelError> {
    let target = socks5::handshake(&mut socks).await?;

    if policy.block_ipv6 && target.host.parse::<std::net::Ipv6Addr>().is_ok() {
        let _ = socks5::reply_error(&mut socks, socks5::ADDRESS_UNSUPPORTED).await;
        return Err(TunnelError::Io(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            "IPv6 destination refused by policy",
        )));
    }

    if policy.bypasses(&target.host) {
        let dial = tokio::time::timeout(
            cfg.handshake_timeout,
            TcpStream::connect((target.host.as_str(), target.port)),
        )
        .await;
        match dial {
            Ok(Ok(mut direct)) => {
                socks5::reply_ok(&mut socks).await?;
                let _ = tokio::io::copy_bidirectional(&mut socks, &mut direct).await;
                return Ok(None);
            }
            _ => {
                let _ = socks5::reply_error(&mut socks, socks5::HOST_UNREACHABLE).await;
                return Err(TunnelError::Io(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    "bypassed destination refused the direct dial",
                )));
            }
        }
    }

    proxy_target(cfg, socks, target).await
}

/// Accept SOCKS5 connections under `policy`.
pub async fn serve_socks_with(
    listener: TcpListener,
    cfg: Arc<ClientConfig>,
    policy: Arc<ClientPolicy>,
    receipts: mpsc::Sender<Receipt>,
) -> std::io::Result<()> {
    loop {
        let (socket, peer) = listener.accept().await?;
        let cfg = cfg.clone();
        let policy = policy.clone();
        let receipts = receipts.clone();
        tokio::spawn(async move {
            match proxy_one_with(&cfg, socket, &policy).await {
                Ok(Some(receipt)) => {
                    let _ = receipts.send(receipt).await;
                }
                Ok(None) => {}
                Err(e) => tracing::debug!(%peer, error = %e, "tunnel session failed"),
            }
        });
    }
}

#[cfg(test)]
mod policy_tests {
    use super::ClientPolicy;

    #[test]
    fn suffixes_and_exact_hosts_match_but_lookalikes_do_not() {
        let policy = ClientPolicy {
            bypass: vec!["bank.example".into(), "*.corp.internal".into()],
            block_ipv6: true,
        };
        assert!(policy.bypasses("bank.example"));
        assert!(policy.bypasses("login.bank.example"));
        assert!(policy.bypasses("mail.corp.internal"));
        assert!(!policy.bypasses("notbank.example"));
        assert!(!policy.bypasses("example.com"));
    }
}
