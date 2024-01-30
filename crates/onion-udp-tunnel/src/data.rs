//! Types for owning and handling UDP datagrams

use crate::error::TrySendError;
use std::net::SocketAddr;

/// Tunneled UDP datagram, fully addressed and with body stored as an owned Vec.
#[derive(Clone, Debug)]
pub struct UdpTunnelData {
    pub local_mapped_addr: SocketAddr,
    pub peer_addr: SocketAddr,
    pub data: Vec<u8>,
}

/// Trait for something that can handle [`UdpTunnelData`]
///
/// This is used for both outgoing and incoming UDP.
///
#[async_trait::async_trait]
pub trait UdpDataHandler {
    /// Take ownership of a [`UdpTunnelData`] and handle it somehow
    ///
    /// Returns once the datagram has been enqueued but not necessarily fully
    /// handled. Queue pressure may cause this operation to block.
    ///
    async fn send(&mut self, data: UdpTunnelData);
}

/// Non-blocking [`UdpTunnelData`] handler
///
/// An alternative to [`UdpDataHandler`] which returns immediately if there
/// is no more buffer space. Used only for outgoing datagrams.
///
pub trait NonBlockingUdpDataHandler {
    /// Try to enqueue a UDP datagram, but return it immediately if there's no room
    ///
    fn try_send(&mut self, data: UdpTunnelData) -> Result<(), TrySendError>;
}

/// Input / Output linkage for a [`crate::UdpTunnel`]
///
/// This structure contains configuration specific to the input and output
/// data path. Outgoing datagrams are internally buffered per-allocation,
/// with the queue depth specified. Incoming datagrams are handled by
/// the provided delegate.
///
#[derive(Clone)]
pub struct UdpTunnelInOut<H: UdpDataHandler + Sync + Send + Clone> {
    pub outgoing_queue_depth: usize,
    pub incoming_handler: H,
}
