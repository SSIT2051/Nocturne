//! Tunnel errors.

use nocturne_wire::frame::FrameError;
use nocturne_wire::HandshakeError;

/// Errors produced by the tunnel layer.
#[derive(Debug, thiserror::Error)]
pub enum TunnelError {
    #[error("handshake failed: {0}")]
    Handshake(#[from] HandshakeError),
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol violation: {0}")]
    Protocol(&'static str),
    #[error("relay rejected the connection: {0}")]
    Rejected(String),
    #[error("invalid receipt: {0}")]
    Receipt(String),
    #[error("invalid voucher: {0}")]
    Voucher(String),
    #[error("operation timed out")]
    Timeout,
    #[error("destination is not allowed: {0}")]
    Forbidden(String),
}
