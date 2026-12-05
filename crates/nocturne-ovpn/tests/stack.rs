//! The stack composed end to end: TLS → exporter → key method 2 → data channel.

use nocturne_ovpn::{data::DataChannel, keymethod2, keys, tls};

#[test]
fn a_session_derives_keys_from_tls_and_carries_data() {
    let generated =
        rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).expect("cert");
    let cert = rustls::pki_types::CertificateDer::from(generated.cert.der().to_vec());
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());

    let (mut client, mut server) = tls::pair(cert, key.into(), "localhost").expect("pair");
    let packets = tls::drive_over_control(&mut client, &mut server, 64).expect("handshake");
    assert!(packets >= 3, "control packets exchanged: {packets}");

    // A real secret from the real handshake, not a stand-in.
    let mut client_secret = [0u8; 48];
    let mut server_secret = [0u8; 48];
    client
        .export_keying_material(&mut client_secret, b"EXPERIMENTAL_nocturne", None)
        .expect("client exporter");
    server
        .export_keying_material(&mut server_secret, b"EXPERIMENTAL_nocturne", None)
        .expect("server exporter");
    assert_eq!(client_secret, server_secret, "both sides must agree");

    let material = keymethod2::expand(
        &client_secret,
        &[0x11; 32],
        &[0x22; 32],
        &[0x33; 8],
        &[0x44; 8],
    );
    assert_eq!(material.len(), keymethod2::MATERIAL_LEN);

    let split = keys::split(&material, 32, 32).expect("split");
    assert_ne!(split.send_cipher, split.recv_cipher);
    let client_key: [u8; 32] = split.send_cipher.try_into().expect("32-byte key");

    // The server receives with the client's sending key, which is what the
    // split calls the client cipher.
    let mut sender = DataChannel::new(&client_key);
    let mut receiver = DataChannel::new(&client_key);

    let packet = sender.seal(b"ping through the tunnel").expect("seal");
    assert_eq!(
        receiver.open(&packet).as_deref(),
        Some(&b"ping through the tunnel"[..])
    );
    assert!(receiver.open(&packet).is_none(), "a replay must not decrypt");
}

#[test]
fn the_two_directions_use_different_keys() {
    let material = keymethod2::expand(&[7u8; 48], &[1; 32], &[2; 32], &[3; 8], &[4; 8]);
    let split = keys::split(&material, 32, 32).expect("split");
    assert_ne!(split.send_cipher, split.recv_cipher);
}
