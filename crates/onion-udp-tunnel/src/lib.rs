//! UDP Tunneling over Tor
//!
//! This crate provides the [`UdpTunnel`] type which implements
//! NAT-style UDP tunneling using TURN connections over Tor.

mod auth;
mod client;
mod data;
mod error;
mod proto;

pub use auth::TurnAuth;
use client::TurnClient;
pub use data::{NonBlockingUdpDataHandler, UdpDataHandler, UdpTunnelData, UdpTunnelInOut};
pub use error::{TrySendError, UdpTunnelError};

use arti_client::{TorAddr, TorClient};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tor_rtcompat::Runtime;

/// TURN server configuration
///
#[derive(Clone, Debug, PartialEq)]
pub struct TurnConfig {
    pub tor_addr: TorAddr,
    pub auth: TurnAuth,
}

/// UDP tunnel, transporting datagrams via TURN-over-Tor
///
/// This uses an Arti [`TorClient`] to create TURN allocations as needed,
/// using settings from [`TurnConfig`] and I/O linkage from [`UdpTunnelInOut`].
///
/// The [`UdpTunnel`] itself implements [`UdpDataHandler`] for outgoing
/// datagrams. Incoming datagrams are delegated to the provided cloneable
/// handler. The handler should return as soon as possible, but it may
/// block if a queue is full.
///
pub struct UdpTunnel<R: Runtime, H: UdpDataHandler + Sync + Send + Clone> {
    tor: TorClient<R>,
    turn_config: Arc<TurnConfig>,
    in_out: UdpTunnelInOut<H>,
    mapped_addrs: HashMap<SocketAddr, mpsc::Sender<(SocketAddr, Vec<u8>)>>,
}

#[async_trait::async_trait]
impl<R: Runtime, H: UdpDataHandler + Sync + Send + Clone + 'static> UdpDataHandler
    for UdpTunnel<R, H>
{
    /// Dispatch a new outgoing UDP datagram
    ///
    /// The TURN allocation and binding will be established asynchronously,
    /// but this call may need to wait for buffer space if the send queues
    /// are already full.
    ///
    async fn send(&mut self, udp: UdpTunnelData) {
        let sender = self.get_or_create_mapped_addr_sender(&udp.local_mapped_addr);
        match sender.send((udp.peer_addr, udp.data)).await {
            Ok(()) => {}
            Err(mpsc::error::SendError((peer_addr, data))) => {
                // The underlying task died and this sender is stale.
                // Try once more. (If it fails again, the task is dying
                // very quickly after startup and we will not keep retrying.)
                let sender = self.create_mapped_addr_sender(&udp.local_mapped_addr);
                let _ = sender.send((peer_addr, data)).await;
            }
        }
    }
}

impl<R: Runtime, H: UdpDataHandler + Sync + Send + Clone + 'static> NonBlockingUdpDataHandler
    for UdpTunnel<R, H>
{
    /// Try to dispatch an outgoing UDP datagram, but don't wait for buffer space
    ///
    /// See our implementation of [`UdpDataHandler::send`] for the variant which does wait.
    ///
    /// If there is no room in the buffer for this mapped address,
    /// returns [`crate::TrySendError`].
    ///
    fn try_send(&mut self, udp: UdpTunnelData) -> Result<(), TrySendError> {
        let sender = self.get_or_create_mapped_addr_sender(&udp.local_mapped_addr);
        match sender.try_send((udp.peer_addr, udp.data)) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full((peer_addr, data))) => {
                Err(TrySendError(UdpTunnelData {
                    local_mapped_addr: udp.local_mapped_addr,
                    peer_addr,
                    data,
                }))
            }
            Err(mpsc::error::TrySendError::Closed((peer_addr, data))) => {
                // The underlying task died and this sender is stale, try once more.
                let sender = self.create_mapped_addr_sender(&udp.local_mapped_addr);
                match sender.try_send((peer_addr, data)) {
                    Err(mpsc::error::TrySendError::Full((peer_addr, data))) => {
                        Err(TrySendError(UdpTunnelData {
                            local_mapped_addr: udp.local_mapped_addr,
                            peer_addr,
                            data,
                        }))
                    }
                    _ => Ok(()),
                }
            }
        }
    }
}

impl<R: Runtime, H: UdpDataHandler + Sync + Send + Clone + 'static> UdpTunnel<R, H> {
    /// Initialize a new tunnel using a specific Tor client
    ///
    /// Requires a [`TorClient`], a [`TurnConfig`], and [`UdpTunnelInOut`].
    /// No connections are opened until the first UDP allocation is made.
    ///
    pub fn new(tor: TorClient<R>, turn_config: TurnConfig, in_out: UdpTunnelInOut<H>) -> Self {
        UdpTunnel {
            tor,
            turn_config: Arc::new(turn_config),
            in_out,
            mapped_addrs: HashMap::new(),
        }
    }

    /// Return a Sender for outgoing data with a specific mapped address.
    ///
    /// If the Sender does not exist yet, we create the background task that
    /// will continue trying to establish a TURN allocation as long as the
    /// Sender has not been closed.
    ///
    fn get_or_create_mapped_addr_sender(
        &mut self,
        addr: &SocketAddr,
    ) -> mpsc::Sender<(SocketAddr, Vec<u8>)> {
        match self.mapped_addrs.get(addr) {
            Some(sender) => sender.clone(),
            None => self.create_mapped_addr_sender(addr),
        }
    }

    /// Start a new background task to create a Sender for one mapped address
    ///
    /// If there is already any Sender associated with the address, it is replaced.
    ///
    fn create_mapped_addr_sender(
        &mut self,
        mapped_address: &SocketAddr,
    ) -> mpsc::Sender<(SocketAddr, Vec<u8>)> {
        let (sender, receiver) = mpsc::channel(self.in_out.outgoing_queue_depth);
        Self::launch_allocation_task(
            self.tor.clone(),
            self.turn_config.clone(),
            self.in_out.incoming_handler.clone(),
            *mapped_address,
            receiver,
        );
        self.mapped_addrs
            .insert(mapped_address.to_owned(), sender.clone());
        sender
    }

    /// Start a background task for managing one TURN allocation
    ///
    /// This task will live until the underlying TCP connection closes for any
    /// reason or the mapping expires. If additional datagrams are sent to its
    /// mapped address after the task has ended, it will be restarted.
    ///
    fn launch_allocation_task(
        tor: TorClient<R>,
        turn_config: Arc<TurnConfig>,
        incoming_handler: H,
        mapped_address: SocketAddr,
        mut receiver: mpsc::Receiver<(SocketAddr, Vec<u8>)>,
    ) -> JoinHandle<Result<(), UdpTunnelError>> {
        tokio::task::spawn(async move {
            log::debug!(
                "Beginning allocation task for mapped_address {:?}",
                mapped_address
            );
            let stream = tor.connect(turn_config.tor_addr.to_owned()).await?;
            log::debug!(
                "TURN connection established for use with mapped_address {:?}",
                mapped_address
            );

            let mut client =
                TurnClient::new(stream, &turn_config.auth, mapped_address, incoming_handler)
                    .await
                    .map_err(|e| {
                        log::error!("TURN client error, {:?}", e);
                        e
                    })?;
            log::debug!("TURN allocation established");

            while let Some((peer, data)) = receiver.recv().await {
                client.send(peer, &data).await?;
            }
            Ok(())
        })
    }
}
