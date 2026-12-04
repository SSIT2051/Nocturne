//! End to end: SOCKS5 client -> encrypted tunnel -> relay -> echo server.
//!
//! This exercises every layer together: SOCKS5 parsing, the handshake, framed
//! data transfer in both directions, and the receipt exchange at teardown.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::{proxy_one, serve_session, ClientConfig, RelayConfig, UpstreamConfig};
use nocturne_wire::{ReplayCache, SecureStream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

async fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if socket.write_all(&buf[..n]).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
    addr
}

struct Relay {
    addr: SocketAddr,
    identity: Identity,
    static_key: StaticKey,
}

fn server_config(cfg: &RelayConfig) -> nocturne_wire::ServerConfig {
    nocturne_wire::ServerConfig {
        identity: cfg.identity.clone(),
        static_key: cfg.static_key.clone(),
    }
}

async fn start_relay(price_per_mb: u64) -> (Relay, mpsc::Receiver<nocturne_tunnel::Settlement>) {
    start_relay_with(price_per_mb, None).await
}

async fn start_relay_with(
    price_per_mb: u64,
    upstream: Option<UpstreamConfig>,
) -> (Relay, mpsc::Receiver<nocturne_tunnel::Settlement>) {
    let identity = Identity::generate();
    let static_key = StaticKey::generate();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let cfg = RelayConfig {
        identity: identity.clone(),
        static_key: static_key.clone(),
        price_per_mb,
        epoch: 3,
        allow_private_targets: true,
        max_session_bytes: 0,
        allowed_ports: None,
        require_voucher: false,
        max_unpaid_bytes: 6 * 1024 * 1024,
        replay: std::sync::Arc::new(tokio::sync::Mutex::new(nocturne_wire::ReplayCache::new(
            600,
        ))),
        connect_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        upstream,
    };
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let cfg = cfg.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let accepted = {
                    let mut replay = cfg.replay.lock().await;
                    SecureStream::accept(socket, &server_config(&cfg), &mut replay).await
                };
                let Ok(secure) = accepted else {
                    return;
                };
                if let Ok(settlement) = serve_session(secure, &cfg).await {
                    let _ = tx.send(settlement).await;
                }
            });
        }
    });

    (
        Relay {
            addr,
            identity,
            static_key,
        },
        rx,
    )
}

async fn socks_request(socks: &mut TcpStream, target: SocketAddr) -> bool {
    socks.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut greeting = [0u8; 2];
    socks.read_exact(&mut greeting).await.unwrap();
    if greeting != [0x05, 0x00] {
        return false;
    }
    let ip = match target {
        SocketAddr::V4(v4) => v4.ip().octets().to_vec(),
        SocketAddr::V6(_) => panic!("test uses IPv4"),
    };
    let mut req = vec![0x05, 0x01, 0x00, 0x01];
    req.extend_from_slice(&ip);
    req.extend_from_slice(&target.port().to_be_bytes());
    socks.write_all(&req).await.unwrap();
    let mut reply = [0u8; 10];
    socks.read_exact(&mut reply).await.unwrap();
    reply[1] == 0
}

#[tokio::test]
async fn socks_client_reaches_echo_through_relay_and_gets_a_receipt() {
    let echo = echo_server().await;
    let (relay, mut receipts) = start_relay(1_000).await;

    let client_identity = Identity::generate();
    let client_static = StaticKey::generate();
    let cfg = Arc::new(ClientConfig {
        identity: client_identity.clone(),
        static_key: client_static,
        relay_static: relay.static_key.public_key(),
        relay_identity: relay.identity.public_key(),
        relay_addr: relay.addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(1_000),
        channel: None,
    });

    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    let (tx, mut rx) = mpsc::channel(4);
    let cfg_clone = cfg.clone();
    tokio::spawn(async move {
        let (socket, _) = socks_listener.accept().await.unwrap();
        if let Ok(Some(receipt)) = proxy_one(&cfg_clone, socket).await {
            let _ = tx.send(receipt).await;
        }
    });

    let mut app = TcpStream::connect(socks_addr).await.unwrap();
    assert!(socks_request(&mut app, echo).await);

    let payload = b"nocturne tunnel test payload";
    app.write_all(payload).await.unwrap();
    let mut echoed = vec![0u8; payload.len()];
    app.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, payload);

    app.shutdown().await.unwrap();

    let receipt = timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("client side receipt within timeout")
        .expect("client side receipt present");
    receipt.validate().expect("client receipt is valid");
    assert_eq!(receipt.relay, relay.identity.address());
    assert_eq!(receipt.client, client_identity.address());
    assert_eq!(receipt.epoch, 3);
    assert_eq!(receipt.bytes_up, payload.len() as u64);
    assert_eq!(receipt.bytes_down, payload.len() as u64);
    assert_eq!(receipt.amount(), 1_000);

    let settlement = timeout(Duration::from_secs(10), receipts.recv())
        .await
        .expect("relay side settlement within timeout")
        .expect("relay side settlement present");
    let relay_receipt = settlement.receipt.expect("relay side receipt present");
    relay_receipt.validate().expect("relay receipt is valid");
    assert_eq!(relay_receipt.id(), receipt.id());
}

#[tokio::test]
async fn two_relay_chain_carries_traffic() {
    let echo = echo_server().await;
    let (exit, _exit_rx) = start_relay(1_000).await;
    let (entry, _entry_rx) = start_relay_with(
        1_000,
        Some(UpstreamConfig {
            addr: exit.addr,
            identity_key: exit.identity.public_key(),
            static_key: exit.static_key.public_key(),
        }),
    )
    .await;

    let cfg = Arc::new(ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: entry.static_key.public_key(),
        relay_identity: entry.identity.public_key(),
        relay_addr: entry.addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(1_000),
        channel: None,
    });
    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (socket, _) = socks_listener.accept().await.unwrap();
        let _ = proxy_one(&cfg, socket).await;
    });

    let mut app = TcpStream::connect(socks_addr).await.unwrap();
    assert!(socks_request(&mut app, echo).await);
    let payload = b"two relay chain payload";
    app.write_all(payload).await.unwrap();
    let mut echoed = vec![0u8; payload.len()];
    app.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, payload);
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn relay_refuses_private_destination_when_policy_is_off() {
    let echo = echo_server().await;
    let identity = Identity::generate();
    let static_key = StaticKey::generate();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = listener.local_addr().unwrap();
    let cfg = RelayConfig {
        identity: identity.clone(),
        static_key: static_key.clone(),
        price_per_mb: 1,
        epoch: 0,
        allow_private_targets: false,
        max_session_bytes: 0,
        allowed_ports: None,
        require_voucher: false,
        max_unpaid_bytes: 6 * 1024 * 1024,
        replay: std::sync::Arc::new(tokio::sync::Mutex::new(nocturne_wire::ReplayCache::new(
            600,
        ))),
        connect_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        upstream: None,
    };
    let server_cfg = server_config(&cfg);
    tokio::spawn(async move {
        let mut replay = ReplayCache::new(600);
        let (socket, _) = listener.accept().await.unwrap();
        let secure = SecureStream::accept(socket, &server_cfg, &mut replay)
            .await
            .unwrap();
        let _ = serve_session(secure, &cfg).await;
    });

    let client_cfg = ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: static_key.public_key(),
        relay_identity: identity.public_key(),
        relay_addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(1),
        channel: None,
    };

    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (socket, _) = socks_listener.accept().await.unwrap();
        let _ = proxy_one(&client_cfg, socket).await;
    });

    let mut app = TcpStream::connect(socks_addr).await.unwrap();
    let allowed = socks_request(&mut app, echo).await;
    assert!(!allowed, "SOCKS reply must report failure");
}

/// The relay a client app hosts while it is idle: same accept loop the
/// standalone relay uses, but the counters are the app's evidence of earnings.
#[tokio::test]
async fn hosted_relay_serves_a_peer_and_counts_what_it_earned() {
    let echo = echo_server().await;
    let identity = Identity::generate();
    let static_key = StaticKey::generate();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = listener.local_addr().unwrap();

    let cfg = Arc::new(RelayConfig {
        identity: identity.clone(),
        static_key: static_key.clone(),
        price_per_mb: 2_000,
        epoch: 0,
        allow_private_targets: true,
        max_session_bytes: 0,
        allowed_ports: None,
        require_voucher: false,
        max_unpaid_bytes: 6 * 1024 * 1024,
        replay: std::sync::Arc::new(tokio::sync::Mutex::new(nocturne_wire::ReplayCache::new(
            600,
        ))),
        connect_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        upstream: None,
    });

    let stats = Arc::new(nocturne_tunnel::RelayStats::default());
    let (relay_tx, mut relay_rx) = mpsc::channel(4);
    tokio::spawn(nocturne_tunnel::serve_relay(
        listener,
        cfg,
        stats.clone(),
        relay_tx,
    ));

    // A peer using the hosted relay, exactly like any other client.
    let cfg = Arc::new(ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: static_key.public_key(),
        relay_identity: identity.public_key(),
        relay_addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(2_000),
        channel: None,
    });

    let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socks_addr = socks_listener.local_addr().unwrap();
    let cfg_clone = cfg.clone();
    tokio::spawn(async move {
        let (socket, _) = socks_listener.accept().await.unwrap();
        let _ = proxy_one(&cfg_clone, socket).await;
    });

    let mut app = TcpStream::connect(socks_addr).await.unwrap();
    assert!(socks_request(&mut app, echo).await);

    let payload = vec![0xABu8; 2048];
    app.write_all(&payload).await.unwrap();
    let mut echoed = vec![0u8; payload.len()];
    app.read_exact(&mut echoed).await.unwrap();
    assert_eq!(echoed, payload);
    app.shutdown().await.unwrap();

    let settlement = timeout(Duration::from_secs(10), relay_rx.recv())
        .await
        .expect("hosted relay issued a settlement")
        .expect("settlement present");
    let receipt = settlement.receipt.expect("receipt present");
    receipt.validate().expect("receipt is valid");

    let snapshot = stats.snapshot();
    assert_eq!(snapshot.sessions, 1, "one session served");
    assert_eq!(snapshot.bytes, 2 * payload.len() as u64);
    assert_eq!(
        snapshot.earned, 2_000,
        "one mebibyte at the advertised price"
    );
}

/// Split tunnelling: a bypassed host is dialled directly and never reaches the
/// relay, so no receipt is issued for it.
#[tokio::test]
async fn bypassed_host_is_dialled_directly() {
    use nocturne_tunnel::{proxy_one_with, ClientPolicy};

    let echo = echo_server().await;
    let (relay, mut receipts) = start_relay(1_000).await;

    let cfg = Arc::new(ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: relay.static_key.public_key(),
        relay_identity: relay.identity.public_key(),
        relay_addr: relay.addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(1_000),
        channel: None,
    });
    let policy = Arc::new(ClientPolicy {
        bypass: vec!["127.0.0.1".into()],
        block_ipv6: true,
    });

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cfg_clone = cfg.clone();
    let policy_clone = policy.clone();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let _ = proxy_one_with(&cfg_clone, socket, &policy_clone).await;
    });

    let mut app = TcpStream::connect(addr).await.unwrap();
    assert!(socks_request(&mut app, echo).await);
    app.write_all(b"direct").await.unwrap();
    let mut echoed = [0u8; 6];
    app.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"direct");
    app.shutdown().await.unwrap();

    // The relay must not have seen this flow.
    assert!(
        timeout(Duration::from_millis(500), receipts.recv())
            .await
            .is_err(),
        "a bypassed flow must not reach the relay"
    );
}

/// A malicious relay bills more bytes than it carried. The client must refuse
/// the receipt instead of countersigning it.
#[tokio::test]
async fn client_rejects_an_inflated_receipt() {
    use futures::StreamExt;
    use nocturne_tunnel::frame::{channel, recv_frame, send_frame, TunnelFrame};
    use nocturne_tunnel::Session;

    let relay_id = Identity::generate();
    let relay_static = StaticKey::generate();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = listener.local_addr().unwrap();

    let server_id = relay_id.clone();
    let server_static = relay_static.clone();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut replay = ReplayCache::new(600);
        let secure = SecureStream::accept(
            socket,
            &nocturne_wire::ServerConfig {
                identity: server_id.clone(),
                static_key: server_static,
            },
            &mut replay,
        )
        .await
        .unwrap();
        let session = secure.session().clone();
        let (mut sink, mut source) = channel(secure).split();
        assert!(matches!(
            recv_frame(&mut source).await.unwrap(),
            Some(TunnelFrame::Connect { .. })
        ));
        send_frame(&mut sink, &TunnelFrame::Ok).await.unwrap();

        let mut bytes = 0u64;
        loop {
            match recv_frame(&mut source).await.unwrap() {
                Some(TunnelFrame::Data(data)) => bytes += data.len() as u64,
                Some(TunnelFrame::Eof) | None => break,
                _ => {}
            }
        }
        send_frame(&mut sink, &TunnelFrame::Eof).await.unwrap();

        let mut receipt = nocturne_tunnel::Receipt {
            version: nocturne_tunnel::receipt::RECEIPT_VERSION,
            relay: server_id.address(),
            client: session.peer_address,
            relay_pubkey: server_id.public_key(),
            client_pubkey: session.peer_identity,
            session_id: session.session_id,
            epoch: 0,
            bytes_up: bytes + 2 * 1_048_576,
            bytes_down: 0,
            price_per_mb: 1_000,
            issued_at: 1,
            relay_sig: [0u8; 64],
            client_sig: [0u8; 64],
        };
        receipt.sign_relay(&server_id);
        let _ = send_frame(&mut sink, &TunnelFrame::Receipt(Box::new(receipt))).await;
    });

    let cfg = ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: relay_static.public_key(),
        relay_identity: relay_id.public_key(),
        relay_addr,
        handshake_timeout: Duration::from_secs(5),
        receipt_timeout: Duration::from_secs(5),
        relay_price_per_mb: Some(1_000),
        channel: None,
    };
    let relay = TcpStream::connect(relay_addr).await.unwrap();
    let session = Session::open(&cfg, relay, "example.com", 80).await.unwrap();
    let (mut app, mut peer) = tokio::io::duplex(64);
    peer.write_all(b"hello").await.unwrap();
    peer.shutdown().await.unwrap();
    let mut out = tokio::io::sink();
    let err = session.pump(&mut app, &mut out).await.unwrap_err();
    assert!(
        matches!(err, nocturne_tunnel::TunnelError::Receipt(_)),
        "client must reject an inflated receipt, got {err:?}"
    );
}
