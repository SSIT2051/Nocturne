//! A TLS handshake between two endpoints over real UDP sockets.

use std::sync::Arc;
use std::time::Duration;

use nocturne_ovpn::link::UdpLink;
use nocturne_ovpn::session::{Endpoint, Session};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

fn configs() -> (Arc<rustls::ClientConfig>, Arc<rustls::ServerConfig>) {
    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).expect("cert");
    let cert = CertificateDer::from(generated.cert.der().to_vec());
    let key = PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());

    let server = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())
        .expect("server config");

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).expect("root");
    let client = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    (Arc::new(client), Arc::new(server))
}

#[test]
fn the_handshake_completes_over_udp() {
    let (client_config, server_config) = configs();
    let timeout = Duration::from_millis(100);

    let client_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("client link");
    let server_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("server link");
    let client_addr = client_link.local_addr().expect("client addr");
    let server_addr = server_link.local_addr().expect("server addr");

    let client_tls =
        nocturne_ovpn::session::client_endpoint(client_config, "localhost").expect("client tls");
    let server_tls = rustls::ServerConnection::new(server_config).expect("server tls");

    let mut client = Session::new(
        client_link,
        server_addr,
        Endpoint::Client(client_tls),
        [1u8; 8],
    );
    let mut server = Session::new(
        server_link,
        client_addr,
        Endpoint::Server(server_tls),
        [2u8; 8],
    );

    client.open().expect("open");

    let mut rounds = 0;
    while (client.is_handshaking() || server.is_handshaking()) && rounds < 64 {
        client.flush().expect("client flush");
        let _ = server.pump_once().expect("server pump");
        server.flush().expect("server flush");
        let _ = client.pump_once().expect("client pump");
        rounds += 1;
    }

    assert!(
        !client.is_handshaking(),
        "client still handshaking after {rounds} rounds"
    );
    assert!(
        !server.is_handshaking(),
        "server still handshaking after {rounds} rounds"
    );
}

#[test]
fn a_datagram_from_an_unexpected_peer_is_refused() {
    let (client_config, _) = configs();
    let timeout = Duration::from_millis(50);
    let link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("link");
    let stranger = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).expect("stranger");
    let tls = nocturne_ovpn::session::client_endpoint(client_config, "localhost").expect("tls");

    let mut session = Session::new(
        link,
        "127.0.0.1:1".parse().unwrap(),
        Endpoint::Client(tls),
        [3u8; 8],
    );

    let packet = nocturne_ovpn::ControlPacket {
        opcode: nocturne_ovpn::Opcode::ControlV1,
        key_id: 0,
        session_id: [9u8; 8],
        ack_ids: Vec::new(),
        remote_session_id: None,
        packet_id: 0,
        payload: b"not from the peer".to_vec(),
    };
    stranger
        .send(&packet, session.link.local_addr().expect("addr"))
        .expect("send");

    let err = session.pump_once().expect_err("must refuse");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn key_method_two_crosses_the_live_session() {
    use nocturne_ovpn::keymethod2::ClientRequest;

    let (client_config, server_config) = configs();
    let timeout = Duration::from_millis(100);
    let client_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let server_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let client_addr = client_link.local_addr().unwrap();
    let server_addr = server_link.local_addr().unwrap();

    let mut client = Session::new(
        client_link,
        server_addr,
        Endpoint::Client(
            nocturne_ovpn::session::client_endpoint(client_config, "localhost").unwrap(),
        ),
        [7u8; 8],
    );
    let mut server = Session::new(
        server_link,
        client_addr,
        Endpoint::Server(rustls::ServerConnection::new(server_config).unwrap()),
        [8u8; 8],
    );

    client.open().unwrap();
    client.drive(&mut server, 64).unwrap();

    let request = ClientRequest {
        key_source: [0x11; 32],
        options: "V4".into(),
        username: "tahmid".into(),
        password: "hunter2".into(),
    };
    client.write_app(&request.encode()).unwrap();

    let mut received = Vec::new();
    for _ in 0..8 {
        client.exchange(&mut server, 1).unwrap();
        received = server.read_app().unwrap();
        if !received.is_empty() {
            break;
        }
    }

    assert!(
        !received.is_empty(),
        "no plaintext; server dropped {}, client dropped {}",
        server.dropped,
        client.dropped
    );
    assert_eq!(ClientRequest::decode(&received), Some(request));
}

#[test]
fn a_data_packet_crosses_the_live_session() {
    use nocturne_ovpn::data::DataChannel;
    use nocturne_ovpn::keys;

    let (client_config, server_config) = configs();
    let timeout = Duration::from_millis(100);
    let client_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let server_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let client_addr = client_link.local_addr().unwrap();
    let server_addr = server_link.local_addr().unwrap();

    let mut client = Session::new(
        client_link,
        server_addr,
        Endpoint::Client(
            nocturne_ovpn::session::client_endpoint(client_config, "localhost").unwrap(),
        ),
        [5u8; 8],
    );
    let mut server = Session::new(
        server_link,
        client_addr,
        Endpoint::Server(rustls::ServerConnection::new(server_config).unwrap()),
        [6u8; 8],
    );

    client.open().unwrap();
    client.drive(&mut server, 64).unwrap();

    let material = keys::for_key_id(&[0x33u8; keys::KEY_ID_STRIDE], 0, 32, 32).unwrap();
    let client_key: [u8; 32] = material.send_cipher.try_into().unwrap();
    let mut sender = DataChannel::new(&client_key);
    let mut receiver = DataChannel::new(&client_key);

    client.send_data(&mut sender, b"a packet through the tunnel").unwrap();

    let mut got = None;
    for _ in 0..4 {
        if let Some(payload) = server.recv_data(&mut receiver).unwrap() {
            got = Some(payload);
            break;
        }
    }
    assert_eq!(got.as_deref(), Some(&b"a packet through the tunnel"[..]));
}
