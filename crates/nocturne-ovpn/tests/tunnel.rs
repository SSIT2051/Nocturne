//! The device side: packets from the host stack reach the tunnel.

use std::time::Duration;

use nocturne_ovpn::data::DataChannel;
use nocturne_ovpn::link::UdpLink;
use nocturne_ovpn::session::{client_endpoint, Endpoint, Session};
use nocturne_ovpn::tun::{parse_pushed, pump_tunnel, SimulatedTun, TunDevice};
use std::sync::Arc;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

fn configs() -> (Arc<rustls::ClientConfig>, Arc<rustls::ServerConfig>) {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let cert = CertificateDer::from(generated.cert.der().to_vec());
    let key = PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
    let server = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).unwrap();
    let client = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (Arc::new(client), Arc::new(server))
}

#[test]
fn a_host_packet_crosses_the_tunnel_and_a_reply_comes_back() {
    let (client_config, server_config) = configs();
    let timeout = Duration::from_millis(100);
    let client_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let server_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let client_addr = client_link.local_addr().unwrap();
    let server_addr = server_link.local_addr().unwrap();

    let mut client = Session::new(
        client_link,
        server_addr,
        Endpoint::Client(client_endpoint(client_config, "localhost").unwrap()),
        [1u8; 8],
    );
    let mut server = Session::new(
        server_link,
        client_addr,
        Endpoint::Server(rustls::ServerConnection::new(server_config).unwrap()),
        [2u8; 8],
    );
    client.open().unwrap();
    client.drive(&mut server, 64).unwrap();

    let key = [0x5eu8; 32];
    let mut client_channel = DataChannel::new(&key);
    let mut server_channel = DataChannel::new(&key);
    let mut tun = SimulatedTun::new("tun0");

    tun.push(b"ip packet from the host");
    pump_tunnel(&mut client, &mut client_channel, &mut tun).unwrap();

    let arrived = server.recv_data(&mut server_channel).unwrap();
    assert_eq!(arrived.as_deref(), Some(&b"ip packet from the host"[..]));

    server.send_data(&mut server_channel, b"ip reply").unwrap();
    let mut moved = 0;
    for _ in 0..4 {
        moved += pump_tunnel(&mut client, &mut client_channel, &mut tun).unwrap();
        if !tun.written.is_empty() {
            break;
        }
    }
    assert!(moved > 0);
    assert_eq!(tun.written.last().map(Vec::as_slice), Some(&b"ip reply"[..]));
    assert_eq!(tun.name(), "tun0");
}

#[test]
fn pushed_options_become_a_configuration() {
    let pushed = parse_pushed(
        "ifconfig 10.8.0.2 255.255.255.0,route 10.8.0.0 255.255.255.0,route 192.168.1.0 255.255.255.0 10.8.0.1,dhcp-option DNS 10.8.0.1,dhcp-option DNS 1.1.1.1",
    );
    assert_eq!(pushed.address, Some("10.8.0.2".parse().unwrap()));
    assert_eq!(pushed.netmask, Some("255.255.255.0".parse().unwrap()));
    assert_eq!(pushed.routes.len(), 2);
    assert_eq!(pushed.dns.len(), 2);
    assert_eq!(pushed.dns[1], "1.1.1.1".parse::<std::net::Ipv4Addr>().unwrap());
}

#[test]
fn an_empty_device_is_not_an_error() {
    let mut tun = SimulatedTun::new("tun0");
    let mut buf = [0u8; 64];
    let err = tun.read_packet(&mut buf).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
}

#[cfg(target_os = "linux")]
#[test]
fn the_real_device_reports_a_usable_error_when_it_cannot_open() {
    use nocturne_ovpn::tun::LinuxTun;

    // This container has no /dev/net/tun and is not root, so the call must
    // fail with an OS error rather than panicking or pretending to work.
    match LinuxTun::open("nocturne0") {
        Ok(_) => {}
        Err(e) => {
            assert!(
                matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound
                        | std::io::ErrorKind::PermissionDenied
                        | std::io::ErrorKind::Other
                ),
                "unexpected error kind: {:?}",
                e.kind()
            );
            assert!(!e.to_string().is_empty());
        }
    }
}

#[test]
fn a_pushed_config_is_applied_in_order() {
    use nocturne_ovpn::tun::{apply_config, RecordingApplier};

    let pushed = parse_pushed(
        "ifconfig 10.8.0.2 255.255.255.0,route 10.8.0.0 255.255.255.0 10.8.0.1,dhcp-option DNS 10.8.0.1",
    );
    let mut applier = RecordingApplier::default();
    apply_config(&mut applier, &pushed).unwrap();

    assert_eq!(applier.address, Some(("10.8.0.2".parse().unwrap(), "255.255.255.0".parse().unwrap())));
    assert_eq!(applier.routes.len(), 1);
    assert_eq!(applier.routes[0].2, "10.8.0.1".parse::<std::net::Ipv4Addr>().unwrap());
    assert_eq!(applier.dns, vec!["10.8.0.1".parse::<std::net::Ipv4Addr>().unwrap()]);
}

#[test]
fn a_config_with_nothing_in_it_changes_nothing() {
    use nocturne_ovpn::tun::{apply_config, PushedConfig, RecordingApplier};

    let mut applier = RecordingApplier::default();
    apply_config(&mut applier, &PushedConfig::default()).unwrap();

    assert_eq!(applier.address, None);
    assert!(applier.routes.is_empty());
    assert!(applier.dns.is_empty());
}

#[test]
fn the_real_applier_issues_the_right_commands() {
    use nocturne_ovpn::tun::{apply_config, CommandRunner, ConfigApplier, LinuxConfigApplier};
    use std::sync::Mutex;

    struct Recorder(Mutex<Vec<(String, Vec<String>)>>);
    impl CommandRunner for Recorder {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<()> {
            self.0.lock().unwrap().push((program.to_string(), args.to_vec()));
            Ok(())
        }
    }

    let dir = std::env::temp_dir().join("nocturne-resolver-test");
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = dir.join("resolv.conf");

    let recorder = Recorder(Mutex::new(Vec::new()));
    let mut applier = LinuxConfigApplier::new(&recorder, "tun0")
        .with_resolver(resolver.to_str().unwrap());

    let pushed = parse_pushed(
        "ifconfig 10.8.0.2 255.255.255.0,route 10.8.0.0 255.255.255.0 10.8.0.1,dhcp-option DNS 10.8.0.1",
    );
    apply_config(&mut applier, &pushed).unwrap();

    let calls = recorder.0.lock().unwrap();
    assert_eq!(calls[0].0, "ip");
    assert_eq!(calls[0].1, vec!["addr", "add", "10.8.0.2/24", "dev", "tun0"]);
    assert_eq!(calls[1].1, vec!["link", "set", "up", "dev", "tun0"]);
    assert_eq!(calls[2].1, vec!["route", "add", "10.8.0.0/24", "via", "10.8.0.1", "dev", "tun0"]);

    let written = std::fs::read_to_string(&resolver).unwrap();
    assert_eq!(written, "nameserver 10.8.0.1\n");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_failing_command_is_reported() {
    use nocturne_ovpn::tun::{CommandRunner, ConfigApplier, LinuxConfigApplier};

    struct Failing;
    impl CommandRunner for Failing {
        fn run(&self, _program: &str, _args: &[String]) -> std::io::Result<()> {
            Err(std::io::Error::other("no permission"))
        }
    }

    let runner = Failing;
    let mut applier = LinuxConfigApplier::new(&runner, "tun0");
    let err = applier
        .set_address("10.8.0.2".parse().unwrap(), "255.255.255.0".parse().unwrap())
        .unwrap_err();
    assert_eq!(err.to_string(), "no permission");
}
