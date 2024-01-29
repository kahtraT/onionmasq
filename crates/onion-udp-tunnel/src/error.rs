use crate::client::UdpTunnelData;
use std::net::SocketAddr;
use tokio::sync::mpsc;
use turn::proto::channum::ChannelNumber;

/// Error types associated with the UDP tunneling subsystem
#[derive(thiserror::Error, Debug)]
pub enum UdpTunnelError {
    #[error("{0}")]
    Turn(#[from] turn::Error),

    #[error("{0}")]
    Stun(#[from] stun::Error),

    #[error("{0}")]
    Tor(#[from] arti_client::Error),

    #[error("{0}")]
    Io(#[from] std::io::Error),

    #[error("Unsuccessful STUN transaction")]
    UnsuccessfulStunTransaction,

    #[error("Datagram would be too large to encode")]
    DatagramTooLarge,

    #[error("The server requires authorization, but no method was provided")]
    AuthRequired,

    #[error("Too many concurrent peers")]
    TooManyPeers,

    #[error("Unable to enqueue additional channel bindings")]
    SendChannelBinding(#[from] mpsc::error::SendError<(ChannelNumber, SocketAddr)>),

    #[error("Allocation has expired")]
    AllocationExpired,
}

/// Single-purpose Error type for `try_send`
#[derive(thiserror::Error, Debug)]
#[error("Nonblocking send has no remaining buffer space")]
pub struct TrySendError(pub UdpTunnelData);
