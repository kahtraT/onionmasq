//! UDP Tunneling with TURN over Tor
//!
//! This builds on the TURN protocol utilities from the `webrtc` crate and the
//! TURN-over-TCP client from the `turn-tcp-client` crate. Here we add logic
//! for managing multiple allocations and interoperating with onion-tunnel
//! features, presenting a high-level interface for sending and
//! receiving tunneled datagrams.
//!

use crate::config::TurnConfig;
use arti_client::{DataReader, TorClient};
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Instant};
use tokio::{
    sync::{mpsc, Notify},
    task::JoinHandle,
};
use tor_rtcompat::Runtime;
use turn_tcp_client::{
    allocation::{ChannelBindAction, TurnAllocation, TurnAllocationRead, TurnReaderSignal},
    channel::ChannelNumber,
    proto::{TurnTcpRead, TurnTcpWrite},
};

/// Maximum number of outgoing datagrams to queue per [`TurnAllocation`]
const TX_QUEUE_PER_ALLOCATION: usize = 32;

/// Maximum number of incoming datagrams to queue per [`UdpTunnel`]
const RX_QUEUE_PER_TUNNEL: usize = 32;

/// Maximum number of binding requests we will issue between received ChannelData messages
const MAX_CHANNEL_BINDING_BACKLOG: usize = 256;

/// Maximum number of [`TurnReaderSignals`] that will be queued between outgoing [`UdpData`] messages
const MAX_READER_SIGNAL_BACKLOG: usize = 128;

/// Incoming datagram sender
#[derive(Clone)]
struct IncomingDatagramSender {
    recv_notify: Arc<Notify>,
    udp_sender: mpsc::Sender<UdpData>,
}

impl IncomingDatagramSender {
    /// Try to enqueue a UDP datagram for delivery into the VPN interior
    async fn send(&self, data: UdpData) {
        tracing::trace!("Dispatching received UDP datagram, {:?}", data);
        if self.udp_sender.send(data).await.is_ok() {
            self.recv_notify.notify_one();
        } else {
            tracing::warn!("Dropping UDP, tunnel incoming buffer exhausted")
        }
    }
}

/// Owned UDP datagram, received by the [`UdpTunnel`]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UdpData {
    pub(crate) source: SocketAddr,
    pub(crate) dest: SocketAddr,
    pub(crate) data: Vec<u8>,
}

/// UDP tunnel, transporting datagrams via TURN-over-Tor
///
/// Each tunnel owns zero or more active TURN Allocations, which map
/// to virtualnsource addresses within the VPN.
///
pub(crate) struct UdpTunnel {
    config: Arc<TurnConfig>,
    incoming_sender: IncomingDatagramSender,
    mapped_addr_senders: HashMap<SocketAddr, mpsc::Sender<UdpData>>,
}

impl UdpTunnel {
    /// Create the UDP tunnel subsystem, with a configuration and a path for incoming datagrams.
    ///
    /// When incoming data is ready to process, it will appear in the returned
    /// queue receiver and we will wake one task with the `recv_notify` notifier.
    ///
    pub(crate) fn new(
        config: Arc<TurnConfig>,
        recv_notify: Arc<Notify>,
    ) -> (Self, mpsc::Receiver<UdpData>) {
        let (udp_sender, udp_receiver) = mpsc::channel(RX_QUEUE_PER_TUNNEL);
        let incoming_sender = IncomingDatagramSender {
            recv_notify,
            udp_sender,
        };
        (
            Self {
                config,
                incoming_sender,
                mapped_addr_senders: HashMap::new(),
            },
            udp_receiver,
        )
    }

    /// Return a Sender for outgoing data with a specific mapped address.
    ///
    /// If the Sender does not exist yet, we immediately create a queue for
    /// this address and asynchronously establish a matching allocation.
    ///
    fn get_or_create_mapped_addr_sender<R: Runtime>(
        &mut self,
        tor: &TorClient<R>,
        addr: SocketAddr,
    ) -> mpsc::Sender<UdpData> {
        match self.mapped_addr_senders.get(&addr) {
            Some(sender) => sender.clone(),
            None => self.create_mapped_addr_sender(tor, addr),
        }
    }

    /// Start a new background task to create a Sender for one mapped address
    ///
    /// If there is already any Sender associated with the address, it is replaced.
    ///
    fn create_mapped_addr_sender<R: Runtime>(
        &mut self,
        tor: &TorClient<R>,
        mapped_address: SocketAddr,
    ) -> mpsc::Sender<UdpData> {
        let (sender, receiver) = mpsc::channel(TX_QUEUE_PER_ALLOCATION);
        Self::launch_allocation_task(
            tor.clone(),
            self.config.clone(),
            self.incoming_sender.clone(),
            mapped_address,
            receiver,
        );
        self.mapped_addr_senders
            .insert(mapped_address, sender.clone());
        sender
    }

    /// Start a background task for managing one TURN allocation
    ///
    /// This task will live until the underlying TCP connection closes for any
    /// reason or the mapping expires. If additional datagrams are sent to its
    /// mapped address after the task has ended, it will be restarted.
    ///
    /// If the allocation handshake completes successfully, this launches
    /// a second task for the incoming datagram path before handling the
    /// outgoing datagram path.
    ///
    fn launch_allocation_task<R: Runtime>(
        tor: TorClient<R>,
        config: Arc<TurnConfig>,
        incoming_sender: IncomingDatagramSender,
        mapped_address: SocketAddr,
        mut receiver: mpsc::Receiver<UdpData>,
    ) -> JoinHandle<()> {
        tokio::task::spawn(async move {
            tracing::debug!(
                "Beginning allocation task for mapped address {:?}",
                mapped_address
            );

            // Establish a Tor connection to the TURN relay server
            let stream = match tor.connect(config.tor_addr.to_owned()).await {
                Ok(stream) => {
                    tracing::debug!(
                        "Connected to TURN server {:?} (for mapped address {:?})",
                        config.tor_addr,
                        mapped_address
                    );
                    stream
                }
                Err(e) => {
                    tracing::error!("Can't connect to TURN server, {:?}", e);
                    return;
                }
            };

            // Complete the "Allocation" handshake, authenticating to the server if requested
            let (reader, writer) = stream.split();
            let mut writer = TurnTcpWrite::new(writer);
            let mut reader = TurnTcpRead::new(reader);
            let mut alloc =
                match TurnAllocation::new(&mut writer, &mut reader, &config.auth, Instant::now())
                    .await
                {
                    Ok(alloc) => {
                        tracing::debug!(
                        "UDP allocation for mapped address {:?} complete, relayed address is {:?}",
                        mapped_address,
                        alloc.relayed_address()
                    );
                        alloc
                    }
                    Err(e) => {
                        tracing::error!("Can't establish a TURN allocation, {:?}", e);
                        return;
                    }
                };

            // Start the reader task, which consumes peer mappings and produces `TurnReaderSignal`s
            let (peer_map_sender, peer_map_receiver) = mpsc::channel(MAX_CHANNEL_BINDING_BACKLOG);
            let (signal_sender, mut signal_receiver) = mpsc::channel(MAX_READER_SIGNAL_BACKLOG);
            Self::launch_reader_task(
                reader,
                mapped_address,
                incoming_sender,
                peer_map_receiver,
                signal_sender,
            );

            // Now handle incoming UdpData from the caller and signals from the reader task
            tracing::trace!("Starting write loop for {:?}", mapped_address);
            loop {
                tokio::select! {
                    signal = signal_receiver.recv() => {
                        match signal {
                            Some(signal) => {
                                tracing::trace!("Handling signal in TURN client");
                                if let Err(e) = alloc.handle_signal(signal, Instant::now()) {
                                    tracing::debug!("Error handling signal in TURN client, {:?}", e);
                                    return;
                                }
                            }
                            None => {
                                tracing::debug!("Ending TURN allocation because signal channel closed");
                                return;
                            }
                        }
                    }
                    udp_data = receiver.recv() => {
                        match udp_data {
                            Some(udp_data) => {
                                match alloc.send(&mut writer, Instant::now(), udp_data.dest, &udp_data.data).await {
                                    Err(e) => {
                                        tracing::debug!("Error sending datagram in TURN client, {:?}", e);
                                        return;
                                    }
                                    Ok(status) => {
                                        if let ChannelBindAction::Created = status.action {
                                            if let Err(_) = peer_map_sender.send((udp_data.dest, status.info.number)).await {
                                                tracing::debug!("Ending TURN allocation because peer map channel closed");
                                                return;
                                            }
                                        }
                                    }
                                }
                            }
                            None => {
                                tracing::debug!("Ending TURN allocation because main channel closed");
                                return;
                            }
                        }
                    }
                }
            }
        })
    }

    /// Start the per-allocation task for handling incoming data
    ///
    /// This task's main job is to read incoming datagrams from a `TurnTcpRead`
    /// and direct them to the `IncomingDatagramSender`. Doing this requires
    /// that we maintain a mapping from TURN channel number back to peer address.
    /// This mapping can be updated by incoming channel messages. We also provide
    /// an outgoing channel for "signals" that the TURN client must transport
    /// from its read half back to its write half, to manage nonce rotation.
    ///
    ///
    /// ` will live until the underlying TCP connection closes for any
    /// reason or the mapping expires. If additional datagrams are sent to its
    /// mapped address after the task has ended, it will be restarted.
    ///
    /// If the allocation handshake completes successfully, this launches
    /// a second task for the incoming datagram path before handling the
    /// outgoing datagram path.
    ///
    fn launch_reader_task(
        mut reader: TurnTcpRead<DataReader>,
        mapped_address: SocketAddr,
        incoming_sender: IncomingDatagramSender,
        mut peer_map_receiver: mpsc::Receiver<(SocketAddr, ChannelNumber)>,
        signal_sender: mpsc::Sender<TurnReaderSignal>,
    ) -> JoinHandle<()> {
        tokio::task::spawn(async move {
            let mut peer_map: HashMap<ChannelNumber, SocketAddr> = HashMap::new();
            tracing::trace!("Starting read loop for {:?}", mapped_address);
            loop {
                let read_result = TurnAllocation::read(&mut reader).await;

                // Always drain the peer_map_receiver before processing each read
                while let Ok((peer_addr, peer_channel)) = peer_map_receiver.try_recv() {
                    peer_map.insert(peer_channel, peer_addr);
                }

                match read_result {
                    Err(e) => {
                        tracing::debug!("Ending TURN reader because of read error, {:?}", e);
                        return;
                    }
                    Ok(TurnAllocationRead::Signal(s)) => {
                        if signal_sender.send(s).await.is_err() {
                            tracing::debug!(
                                "Ending TURN reader because signal channel disconnected"
                            );
                            return;
                        }
                    }
                    Ok(TurnAllocationRead::ChannelData(channel, data)) => {
                        match peer_map.get(&channel) {
                            None => {
                                tracing::debug!(
                                    "Unexpected incoming TURN datagram on {:?}",
                                    channel
                                );
                            }
                            Some(peer) => {
                                incoming_sender
                                    .send(UdpData {
                                        source: *peer,
                                        dest: mapped_address,
                                        data,
                                    })
                                    .await;
                            }
                        }
                    }
                }
            }
        })
    }

    /// Try to dispatch an outgoing UDP datagram, but don't wait for buffer space.
    ///
    /// This drops the packet if a queue exists and it's full.
    /// If the queue does not yet exist, it is immediately created
    /// and the underlying allocation is established asynchronously.
    ///
    /// The supplied TorClient is cloned when a new allocation must be created.
    /// The new allocation will be mapped to the `data.source` address.
    ///
    pub(crate) fn try_send<R: Runtime>(&mut self, tor: &TorClient<R>, data: UdpData) {
        tracing::trace!("Starting to send UDP datagram, {:?}", data);
        let sender = self.get_or_create_mapped_addr_sender(tor, data.source);
        let dropped = match sender.try_send(data) {
            Ok(()) => false,
            Err(mpsc::error::TrySendError::Full(_data)) => true,
            Err(mpsc::error::TrySendError::Closed(data)) => {
                // The underlying task died and this sender is stale, try once more.
                let sender = self.create_mapped_addr_sender(tor, data.source);
                sender.try_send(data).is_err()
            }
        };
        if dropped {
            tracing::warn!("Dropping UDP, tunnel outgoing buffer exhausted");
        }
    }
}
