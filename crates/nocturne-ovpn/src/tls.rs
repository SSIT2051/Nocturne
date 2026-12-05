//! The TLS control channel.
//!
//! OpenVPN runs TLS *inside* its control packets rather than over the socket,
//! so the TLS records travel as payload through [`crate::stream`] and
//! [`crate::ControlPacket`]. This module holds the handshake driver that
//! pumps a `rustls` connection through that path.

use std::sync::Arc;

use rustls::{ClientConfig, ClientConnection, ServerConfig, ServerConnection};

use crate::{ControlPacket, Opcode};

/// Pump two TLS endpoints until neither has more to say.
///
/// Returns the bytes each side still wants to send, which in OpenVPN become
/// control-packet payloads. Returns an error string if the handshake stalls,
/// so a caller cannot mistake a stalled handshake for a finished one.
pub fn drive(
    client: &mut ClientConnection,
    server: &mut ServerConnection,
    rounds: usize,
) -> Result<(), String> {
    for _ in 0..rounds {
        let mut progressed = false;

        let mut to_server = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut to_server).map_err(|e| e.to_string())?;
        }
        if !to_server.is_empty() {
            server
                .read_tls(&mut to_server.as_slice())
                .map_err(|e| e.to_string())?;
            progressed = true;
        }

        let mut to_client = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut to_client).map_err(|e| e.to_string())?;
        }
        if !to_client.is_empty() {
            client
                .read_tls(&mut to_client.as_slice())
                .map_err(|e| e.to_string())?;
            progressed = true;
        }

        let _ = server.process_new_packets().map_err(|e| e.to_string())?;
        let _ = client.process_new_packets().map_err(|e| e.to_string())?;

        if client.is_handshaking() == false && server.is_handshaking() == false {
            return Ok(());
        }
        if !progressed {
            return Err("handshake stalled with neither side wanting to write".into());
        }
    }
    Err(format!("handshake did not finish in {rounds} rounds"))
}

/// Build a client and server that trust exactly one self-signed certificate.
pub fn pair(
    cert: rustls::pki_types::CertificateDer<'static>,
    key: rustls::pki_types::PrivateKeyDer<'static>,
    name: &str,
) -> Result<(ClientConnection, ServerConnection), String> {
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key)
        .map_err(|e| e.to_string())?;

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).map_err(|e| e.to_string())?;
    let client_config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    let server_name = name
        .to_string()
        .try_into()
        .map_err(|_| "invalid server name".to_string())?;
    let client = ClientConnection::new(Arc::new(client_config), server_name)
        .map_err(|e| e.to_string())?;
    let server = ServerConnection::new(Arc::new(server_config)).map_err(|e| e.to_string())?;
    Ok((client, server))
}


/// Run the handshake with every TLS record carried inside a real control
/// packet: encoded, decoded, reassembled, then handed to the other side.
///
/// Returns how many control packets were exchanged, so a test can assert that
/// traffic actually crossed the wire rather than the two endpoints talking
/// directly.
pub fn drive_over_control(
    client: &mut ClientConnection,
    server: &mut ServerConnection,
    rounds: usize,
) -> Result<usize, String> {
    let mut sent = 0usize;
    for _ in 0..rounds {
        let mut progressed = false;

        let mut to_server = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut to_server).map_err(|e| e.to_string())?;
        }
        if !to_server.is_empty() {
            sent += ship(&to_server, |p| {
                server
                    .read_tls(&mut &p[..])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })?;
            progressed = true;
        }

        let mut to_client = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut to_client).map_err(|e| e.to_string())?;
        }
        if !to_client.is_empty() {
            sent += ship(&to_client, |p| {
                client
                    .read_tls(&mut &p[..])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })?;
            progressed = true;
        }

        let _ = client.process_new_packets().map_err(|e| e.to_string())?;
        let _ = server.process_new_packets().map_err(|e| e.to_string())?;

        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(sent);
        }
        if !progressed {
            return Err("handshake stalled".into());
        }
    }
    Err(format!("handshake did not finish in {rounds} rounds"))
}

/// Fragment bytes into control packets, encode, decode, and deliver.
fn ship(
    bytes: &[u8],
    mut deliver: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<usize, String> {
    let mut count = 0;
    for (index, chunk) in bytes.chunks(crate::stream::CHUNK).enumerate() {
        let packet = ControlPacket {
            opcode: Opcode::ControlV1,
            key_id: 0,
            session_id: [0x5a; 8],
            ack_ids: Vec::new(),
            remote_session_id: None,
            packet_id: index as u32,
            payload: chunk.to_vec(),
        };
        let wire = packet.encode();
        let decoded = ControlPacket::decode(&wire).ok_or("control packet did not decode")?;
        deliver(&decoded.payload)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

    fn config_pair() -> (ClientConnection, ServerConnection) {
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
            .expect("self-signed cert");
        let cert = CertificateDer::from(generated.cert.der().to_vec());
        let key = PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der());
        pair(cert, key.into(), "localhost").expect("config pair")
    }

    #[test]
    fn the_handshake_completes_and_both_sides_agree() {
        let (mut client, mut server) = config_pair();
        drive(&mut client, &mut server, 32).expect("handshake");
        assert!(!client.is_handshaking());
        assert!(!server.is_handshaking());
        let suite = client.negotiated_cipher_suite().expect("suite");
        assert_eq!(
            suite,
            server.negotiated_cipher_suite().expect("suite"),
            "both sides must land on the same suite"
        );
    }

    #[test]
    fn the_handshake_survives_the_control_packet_path() {
        let (mut client, mut server) = config_pair();
        let packets = drive_over_control(&mut client, &mut server, 64).expect("handshake");
        assert!(packets >= 3, "expected several control packets, got {packets}");
        assert!(!client.is_handshaking());
        assert!(!server.is_handshaking());
    }

    #[test]
    fn a_stalled_handshake_is_reported_not_silently_accepted() {
        let (mut client, mut server) = config_pair();
        // Zero rounds: nothing is pumped, so nothing can complete.
        let err = drive(&mut client, &mut server, 0).expect_err("must not report success");
        assert!(err.contains("did not finish"), "unexpected error: {err}");
    }
}
