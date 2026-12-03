//! Android bridge.
//!
//! Kotlin owns the user interface and the `VpnService` lifecycle. This library
//! owns two things it cannot: the relay protocol (SOCKS front end speaking the
//! Nocturne handshake) and the userspace TCP/IP stack that turns the
//! `VpnService` descriptor into flows for that front end.
//!
//! Every entry point is a plain JNI function with a string in and a primitive
//! out, so the Kotlin side needs no code generation.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use nocturne_crypto::{Identity, StaticKey};
use nocturne_tun::device::FdDevice;
use nocturne_tun::TunStats;
use nocturne_tunnel::{serve_socks, ClientConfig};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

struct Session {
    stats: Arc<TunStats>,
    running: Arc<AtomicBool>,
}

static SESSION: OnceLock<Mutex<Option<Session>>> = OnceLock::new();

fn session() -> &'static Mutex<Option<Session>> {
    SESSION.get_or_init(|| Mutex::new(None))
}

fn decode32(hex: &str, what: &str) -> Result<[u8; 32], String> {
    let bytes = hex::decode(hex.trim()).map_err(|_| format!("{what} is not hex"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{what} must be 32 bytes"))
}

/// Start the SOCKS front end and remember the session.
///
/// `relay_identity` and `relay_static` are the pinned relay keys the client
/// learned from the node's registry.
#[no_mangle]
pub extern "system" fn Java_network_nocturne_app_tunnel_TunnelBridge_nativeStart(
    mut env: JNIEnv,
    _class: JClass,
    relay_addr: JString,
    relay_identity: JString,
    relay_static: JString,
    socks_port: jint,
) -> jboolean {
    let read = |env: &mut JNIEnv, value: JString| -> Result<String, String> {
        env.get_string(&value)
            .map(|text| text.into())
            .map_err(|_| "cannot read a string from Kotlin".to_string())
    };

    let (relay_addr, relay_identity, relay_static) = match (
        read(&mut env, relay_addr),
        read(&mut env, relay_identity),
        read(&mut env, relay_static),
    ) {
        (Ok(a), Ok(b), Ok(c)) => (a, b, c),
        _ => return JNI_FALSE,
    };

    let relay: SocketAddr = match relay_addr.parse() {
        Ok(address) => address,
        Err(_) => return JNI_FALSE,
    };
    let identity = match decode32(&relay_identity, "relay identity") {
        Ok(bytes) => bytes,
        Err(_) => return JNI_FALSE,
    };
    let static_key = match decode32(&relay_static, "relay static key") {
        Ok(bytes) => bytes,
        Err(_) => return JNI_FALSE,
    };

    let mut guard = match session().lock() {
        Ok(guard) => guard,
        Err(_) => return JNI_FALSE,
    };
    if guard.is_some() {
        return JNI_TRUE;
    }

    let config = Arc::new(ClientConfig {
        identity: Identity::generate(),
        static_key: StaticKey::generate(),
        relay_static: static_key,
        relay_identity: identity,
        relay_addr: relay,
        handshake_timeout: std::time::Duration::from_secs(12),
        receipt_timeout: std::time::Duration::from_secs(12),
    });
    let stats = Arc::new(TunStats::default());
    let running = Arc::new(AtomicBool::new(true));

    let listen = format!("127.0.0.1:{socks_port}");
    let task_running = running.clone();
    let task_config = config.clone();
    let started = Arc::new(AtomicBool::new(false));
    let started_flag = started.clone();

    thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(_) => return,
        };
        runtime.block_on(async move {
            let listener = match TcpListener::bind(&listen).await {
                Ok(listener) => listener,
                Err(_) => return,
            };
            started_flag.store(true, Ordering::SeqCst);
            let (receipts, _sink) = mpsc::channel(64);
            tokio::select! {
                result = serve_socks(listener, task_config, receipts) => {
                    if let Err(error) = result {
                        tracing::debug!(%error, "socks front end stopped");
                    }
                }
                _ = async {
                    while task_running.load(Ordering::Relaxed) {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                } => {}
            }
        });
    });

    for _ in 0..100 {
        if started.load(Ordering::SeqCst) {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(20));
    }

    *guard = Some(Session { stats, running });
    if started.load(Ordering::SeqCst) {
        JNI_TRUE
    } else {
        *guard = None;
        JNI_FALSE
    }
}

/// Take ownership of a `VpnService` descriptor and pump it through the stack.
#[no_mangle]
pub extern "system" fn Java_network_nocturne_app_tunnel_TunnelBridge_nativeStartTun(
    _env: JNIEnv,
    _class: JClass,
    fd: jint,
    mtu: jint,
    socks_port: jint,
) -> jboolean {
    let stats = {
        let guard = match session().lock() {
            Ok(guard) => guard,
            Err(_) => return JNI_FALSE,
        };
        match guard.as_ref() {
            Some(session) => session.stats.clone(),
            None => return JNI_FALSE,
        }
    };

    let socks = SocketAddr::from(([127, 0, 0, 1], socks_port as u16));
    let mtu = if mtu <= 0 { 1500 } else { mtu as usize };
    thread::spawn(move || {
        let device = FdDevice::new(fd);
        if let Err(error) = nocturne_tun::run(device, socks, mtu, stats) {
            tracing::debug!(%error, "tun loop stopped");
        }
    });
    JNI_TRUE
}

/// Stop accepting new flows. The TUN thread ends when Android closes the fd.
#[no_mangle]
pub extern "system" fn Java_network_nocturne_app_tunnel_TunnelBridge_nativeStop(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Ok(mut guard) = session().lock() {
        if let Some(session) = guard.take() {
            session.running.store(false, Ordering::SeqCst);
        }
    }
}

/// Counters as JSON, so Kotlin can show real numbers without another bridge.
#[no_mangle]
pub extern "system" fn Java_network_nocturne_app_tunnel_TunnelBridge_nativeStats(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let snapshot = session()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|session| session.stats.snapshot()));

    let payload = match snapshot {
        Some(stats) => serde_json::json!({
            "flowsOpened": stats.flows_opened,
            "flowsClosed": stats.flows_closed,
            "bytesUp": stats.bytes_up,
            "bytesDown": stats.bytes_down,
            "dnsQueries": stats.dns_queries,
            "dropped": stats.dropped,
        })
        .to_string(),
        None => "{\"flowsOpened\":0,\"flowsClosed\":0,\"bytesUp\":0,\"bytesDown\":0,\"dnsQueries\":0,\"dropped\":0}".to_string(),
    };

    env.new_string(payload)
        .map(|text| text.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
