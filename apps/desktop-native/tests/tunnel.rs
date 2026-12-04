//! The native client's tunnel path, exercised without a window.
//!
//! A relay is started in-process, the engine is pointed at it, and a plain
//! SOCKS5 client is driven through the front end the engine opened. This is the
//! same code path the window calls when someone presses Connect.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nocturne_crypto::{Identity, StaticKey};
use nocturne_native::engine::{Engine, Relay};
use nocturne_tunnel::{serve_relay, RelayConfig, RelayStats};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const PHRASE: &str =
    "amber anchor aspen atlas aurora basalt beacon birch bramble breeze canyon cedar";

async fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n) = socket.read(&mut buf).await {
                    if n == 0 || socket.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    addr
}

#[test]
fn the_native_client_forwards_a_request_and_counts_it() {
    // The engine owns its own runtime, so the test drives a separate one and
    // drops the engine outside of it.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut engine = Engine::new();
    rt.block_on(body(&mut engine));
}

async fn body(engine: &mut Engine) {
    let echo = echo_server().await;

    let identity = Identity::generate();
    let static_key = StaticKey::generate();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = listener.local_addr().unwrap();
    let (tx, _rx) = mpsc::channel::<nocturne_tunnel::Settlement>(4);
    tokio::spawn(serve_relay(
        listener,
        Arc::new({
            let mut cfg = RelayConfig::new(identity.clone(), static_key.clone(), 1_000);
            // the test's destination is on loopback
            cfg.allow_private_targets = true;
            cfg.allowed_ports = None;
            cfg.connect_timeout = Duration::from_secs(5);
            cfg.receipt_timeout = Duration::from_secs(5);
            cfg
        }),
        Arc::new(RelayStats::default()),
        tx,
    ));

    let relay = Relay {
        endpoint: relay_addr.to_string(),
        price_per_mb: 1_000,
        capacity_mbps: 100,
        region: "global".into(),
        identity_key: hex::encode(identity.public_key()),
        static_key: hex::encode(static_key.public_key()),
    };

    engine.connect_to_relay(
        PHRASE.to_string(),
        "test".into(),
        relay,
        nocturne_tunnel::ClientPolicy::default(),
    );

    let socks = wait_for_socks(engine).expect("the engine opened a front end");
    let mut app = TcpStream::connect(socks).await.unwrap();

    // SOCKS5, no auth, CONNECT to the echo server.
    app.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut greeting = [0u8; 2];
    app.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [0x05, 0x00]);

    let SocketAddr::V4(v4) = echo else {
        panic!("test uses IPv4")
    };
    let mut request = vec![0x05, 0x01, 0x00, 0x01];
    request.extend_from_slice(&v4.ip().octets());
    request.extend_from_slice(&echo.port().to_be_bytes());
    app.write_all(&request).await.unwrap();
    let mut reply = [0u8; 10];
    app.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0x00, "relay accepted the destination");

    let payload = b"native desktop client payload";
    app.write_all(payload).await.unwrap();
    let mut echoed = vec![0u8; payload.len()];
    app.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, payload);
    app.shutdown().await.unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let snapshot = engine.shared().lock().unwrap().tunnel.clone();
        if let Some(tunnel) = snapshot {
            if tunnel.sessions >= 1 {
                assert_eq!(tunnel.bytes, 2 * payload.len() as u64);
                return;
            }
        }
        assert!(Instant::now() < deadline, "session was never counted");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn wait_for_socks(engine: &Engine) -> Option<SocketAddr> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(tunnel) = engine.shared().lock().unwrap().tunnel.clone() {
            if let Ok(addr) = tunnel.socks.parse() {
                return Some(addr);
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
