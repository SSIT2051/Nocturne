//! The `nocturne` command.
//!
//! `self-test` runs a relay and a client in one process over loopback and
//! reports whether a handshake and a data packet completed. `relay` and
//! `client` are the real modes; they need a TUN device to route traffic,
//! which this build does not yet attach.

use std::io;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use nocturne_ovpn::data::DataChannel;
use nocturne_ovpn::link::UdpLink;
use nocturne_ovpn::relay::RelayServer;
use nocturne_ovpn::session::{client_endpoint, Endpoint, Session};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};

const USAGE: &str = "\
nocturne — an OpenVPN-based tunnel

usage:
  nocturne self-test          run a relay and a client over loopback
  nocturne relay --listen ADDR
  nocturne client --server ADDR

Both relay and client stop after the handshake in this build: attaching a
TUN device and pushing routes and DNS is not implemented yet.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("self-test") => match self_test() {
            Ok(()) => {
                println!("ok: handshake and data packet completed");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("self-test failed: {e}");
                ExitCode::FAILURE
            }
        },
        Some("relay") => match run_relay(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("relay: {e}");
                ExitCode::FAILURE
            }
        },
        Some("client") => match run_client(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("client: {e}");
                ExitCode::FAILURE
            }
        },
        Some("--version") => {
            println!("nocturne {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> io::Result<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("missing {name}")))
}

fn generate() -> io::Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>)> {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok((
        CertificateDer::from(generated.cert.der().to_vec()),
        PrivatePkcs8KeyDer::from(generated.key_pair.serialize_der()),
    ))
}

fn server_config(cert: CertificateDer<'static>, key: PrivatePkcs8KeyDer<'static>) -> io::Result<Arc<rustls::ServerConfig>> {
    rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key.into())
        .map(Arc::new)
        .map_err(io::Error::other)
}

fn client_config(cert: CertificateDer<'static>) -> io::Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).map_err(io::Error::other)?;
    Ok(Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

fn configs() -> io::Result<(Arc<rustls::ClientConfig>, Arc<rustls::ServerConfig>)> {
    let (cert, key) = generate()?;

    let server = server_config(cert.clone(), key)?;
    let client = client_config(cert)?;
    Ok((client, server))
}

fn handshake(client: &mut Session, server: &mut RelayServer, rounds: usize) -> io::Result<()> {
    for _ in 0..rounds {
        client.flush()?;
        server.poll()?;
        let _ = client.pump_once()?;
        if server.session.is_some() && !client.is_handshaking() && !server.is_handshaking() {
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "handshake did not complete",
    ))
}

fn self_test() -> io::Result<()> {
    let (client_config, server_config) = configs()?;
    let mut server = RelayServer::bind("127.0.0.1:0".parse().unwrap(), server_config)?;
    let addr: SocketAddr = server.local_addr()?;

    let link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), Duration::from_millis(100))?;
    let mut client = Session::new(
        link,
        addr,
        Endpoint::Client(client_endpoint(client_config, "localhost")?),
        [0x21; 8],
    );
    client.open()?;
    handshake(&mut client, &mut server, 64)?;

    let key = [0x9au8; 32];
    let mut client_channel = DataChannel::new(&key);
    let mut server_channel = DataChannel::new(&key);
    client.send_data(&mut client_channel, b"self-test")?;

    let session = server
        .session
        .as_mut()
        .ok_or_else(|| io::Error::other("no session"))?;
    for _ in 0..8 {
        if let Some(payload) = session.recv_data(&mut server_channel)? {
            if payload == b"self-test" {
                return Ok(());
            }
            return Err(io::Error::other("relay received the wrong payload"));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "relay never received the data packet",
    ))
}

fn run_relay(args: &[String]) -> io::Result<()> {
    let listen: SocketAddr = flag(args, "--listen")?
        .parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let (cert, key) = generate()?;
    if let Some(path) = args
        .iter()
        .position(|a| a == "--cert-out")
        .and_then(|i| args.get(i + 1))
    {
        std::fs::write(path, cert.as_ref())?;
    }
    let mut server = RelayServer::bind(listen, server_config(cert, key)?)?;
    println!("listening {}", server.local_addr()?);
    for _ in 0..600 {
        server.poll()?;
        if server.session.is_some() && !server.is_handshaking() {
            println!("client connected");
            return Ok(());
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "no client"))
}

fn run_client(args: &[String]) -> io::Result<()> {
    let server: SocketAddr = flag(args, "--server")?
        .parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let client_config = match args
        .iter()
        .position(|a| a == "--ca")
        .and_then(|i| args.get(i + 1))
    {
        Some(path) => {
            let der = std::fs::read(path)?;
            client_config(CertificateDer::from(der))?
        }
        None => configs()?.0,
    };
    let link = UdpLink::bind("127.0.0.1:0".parse().unwrap(), Duration::from_millis(100))?;
    let mut client = Session::new(
        link,
        server,
        Endpoint::Client(client_endpoint(client_config, "localhost")?),
        [0x22; 8],
    );
    client.open()?;
    for _ in 0..600 {
        client.flush()?;
        let _ = client.pump_once()?;
        if !client.is_handshaking() {
            println!("connected to {server}");
            return Ok(());
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "handshake"))
}
