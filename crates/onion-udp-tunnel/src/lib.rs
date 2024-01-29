//! UDP Tunneling over Tor
//!
//! This crate provides the [`UdpTunnel`] type which implements
//! NAT-style UDP tunneling using TURN connections over Tor.

mod auth;
mod client;
mod error;
mod proto;

pub use auth::TurnAuth;
use client::TurnClient;
pub use client::UdpTunnelData;
pub use error::{TrySendError, UdpTunnelError};

use arti_client::{TorAddr, TorClient};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tor_rtcompat::PreferredRuntime;

/// TURN server configuration
///
#[derive(Clone, Debug, PartialEq)]
pub struct TurnConfig {
    pub tor_addr: TorAddr,
    pub auth: TurnAuth,
}

/// Input / Output linkage for a [`UdpTunnel`]
///
#[derive(Clone, Debug)]
pub struct UdpTunnelInOut {
    pub incoming_data_sender: mpsc::Sender<UdpTunnelData>,
    pub outgoing_queue_depth: usize,
}

/// Configuration shared internally between [`UdpTunnel`] and its background task
struct UdpTunnelSharedConfig {
    turn_config: TurnConfig,
    in_out: UdpTunnelInOut,
}

/// UDP tunnel, transporting datagrams via TURN-over-Tor
///
/// This uses an Arti [`TorClient`] to create TURN allocations as needed,
/// using settings from [`TurnConfig`] and I/O linkage from [`UdpTunnelInOut`].
///
/// Incoming datagrams are written to a bounded channel via the
/// `incoming_data_sender` in [`UdpTunnelInOut`]. Backpressure on this
/// channel will stall the corresponding per-allocation TCP streams.
///
pub struct UdpTunnel {
    tor: TorClient<PreferredRuntime>,
    config: Arc<UdpTunnelSharedConfig>,
    mapped_addrs: HashMap<SocketAddr, mpsc::Sender<(SocketAddr, Vec<u8>)>>,
}

impl UdpTunnel {
    /// Initialize a new tunnel using a specific Tor client
    ///
    /// No connections are opened until the first UDP allocation is made.
    ///
    pub fn new(
        tor: TorClient<PreferredRuntime>,
        turn_config: TurnConfig,
        in_out: UdpTunnelInOut,
    ) -> Self {
        UdpTunnel {
            tor,
            config: Arc::new(UdpTunnelSharedConfig {
                turn_config,
                in_out,
            }),
            mapped_addrs: HashMap::new(),
        }
    }

    /// Dispatch a new outgoing UDP datagram
    ///
    /// The TURN allocation and binding will be established asynchronously,
    /// but this call may need to wait for buffer space if the send queues
    /// are already full.
    ///
    pub async fn send(&mut self, udp: UdpTunnelData) {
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

    /// Try to dispatch an outgoing UDP datagram, but don't wait for buffer space
    ///
    /// If there is no room in the buffer for this mapped address,
    /// returns [`crate::TrySendError`]
    ///
    pub fn try_send(&mut self, udp: UdpTunnelData) -> Result<(), TrySendError> {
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
        let (sender, receiver) = mpsc::channel(self.config.in_out.outgoing_queue_depth);
        Self::launch_allocation_task(
            self.tor.clone(),
            self.config.clone(),
            mapped_address.to_owned(),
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
        tor: TorClient<PreferredRuntime>,
        config: Arc<UdpTunnelSharedConfig>,
        mapped_address: SocketAddr,
        mut receiver: mpsc::Receiver<(SocketAddr, Vec<u8>)>,
    ) -> JoinHandle<Result<(), UdpTunnelError>> {
        tokio::task::spawn(async move {
            log::debug!(
                "Beginning allocation task for mapped_address {:?}",
                mapped_address
            );
            let stream = tor.connect(config.turn_config.tor_addr.to_owned()).await?;
            log::debug!(
                "TURN connection established for use with mapped_address {:?}",
                mapped_address
            );

            let mut client = TurnClient::new(
                stream,
                &config.turn_config.auth,
                mapped_address,
                config.in_out.incoming_data_sender.to_owned(),
            )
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
