//! Nocturne tunnel: SOCKS5 front end, exit relay and bandwidth accounting.
//!
//! The unit of work is one *session*: a SOCKS5 client asks the local front end
//! for a destination, the front end opens an authenticated
//! [`SecureStream`](nocturne_wire::SecureStream) to a relay, and the relay
//! dials the destination. All traffic after the handshake is AEAD framed by
//! [`nocturne_wire`]; the relay only sees ciphertext and byte counts.
//!
//! When a session ends the relay issues a signed [`Receipt`] describing the
//! bytes it forwarded. The client countersigns it. Either side can submit the
//! countersigned receipt to the chain to pay the relay and to prove the client
//! actually used the network. A receipt is only useful if *both* signatures
//! are present, which stops a relay from minting fake bandwidth and stops a
//! client from forging usage.

#![deny(unsafe_code)]

pub mod client;
pub mod error;
pub mod frame;
pub mod http_proxy;
pub mod net;
pub mod relay;
pub mod session;
pub mod socks5;

pub use client::{
    proxy_one, proxy_one_with, serve_socks, serve_socks_with, ChannelConfig, ClientConfig,
    ClientPolicy,
};
pub use error::TunnelError;
pub use frame::{recv_frame, send_frame, TunnelFrame};
pub use http_proxy::serve_http;
pub use net::is_public_ip;
pub use nocturne_crypto::receipt;
pub use nocturne_crypto::Receipt;
pub use relay::{
    serve_relay, serve_session, RelayConfig, RelaySnapshot, RelayStats, Settlement, UpstreamConfig,
};
pub use session::Session;
pub use socks5::Target;
