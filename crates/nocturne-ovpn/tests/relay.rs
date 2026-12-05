//! A client, a relay and a destination, all over real sockets.

use std::net::UdpSocket;
use std::sync::Arc;
use std::time::Duration;

use nocturne_ovpn::data::DataChannel;
use nocturne_ovpn::keys;
use nocturne_ovpn::link::UdpLink;
use nocturne_ovpn::relay::Relay;
use nocturne_ovpn::session::{client_endpoint, Endpoint, Session};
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
fn the_relay_carries_a_packet_to_a_destination_and_back() {
    let (client_config, server_config) = configs();
    let timeout = Duration::from_millis(100);

    let destination = UdpSocket::bind("127.0.0.1:0").unwrap();
    destination.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let destination_addr = destination.local_addr().unwrap();

    let client_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let relay_link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), timeout).unwrap();
    let client_addr = client_link.local_addr().unwrap();
    let relay_addr = relay_link.local_addr().unwrap();

    let mut client = Session::new(
        client_link,
        relay_addr,
        Endpoint::Client(client_endpoint(client_config, "localhost").unwrap()),
        [1u8; 8],
    );
    let mut relay_session = Session::new(
        relay_link,
        client_addr,
        Endpoint::Server(rustls::ServerConnection::new(server_config).unwrap()),
        [2u8; 8],
    );

    client.open().unwrap();
    client.drive(&mut relay_session, 64).unwrap();

    let material = keys::for_key_id(&[0x44u8; keys::KEY_ID_STRIDE], 0, 32, 32).unwrap();
    let key: [u8; 32] = material.send_cipher.try_into().unwrap();

    let outbound = UdpSocket::bind("127.0.0.1:0").unwrap();
    outbound.set_read_timeout(Some(Duration::from_millis(100))).unwrap();

    let mut relay = Relay::new(relay_session, DataChannel::new(&key), outbound);
    let mut client_channel = DataChannel::new(&key);

    client.send_data(&mut client_channel, b"get /").unwrap();
    relay.pump(destination_addr).unwrap();

    let mut buf = [0u8; 128];
    let (len, from) = destination.recv_from(&mut buf).expect("destination got nothing");
    assert_eq!(&buf[..len], b"get /");

    destination.send_to(b"200 ok", from).unwrap();
    relay.pump(destination_addr).unwrap();

    let mut reply = None;
    for _ in 0..4 {
        if let Some(payload) = client.recv_data(&mut client_channel).unwrap() {
            reply = Some(payload);
            break;
        }
    }
    assert_eq!(reply.as_deref(), Some(&b"200 ok"[..]));
}
