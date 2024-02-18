//! UDP Tunneling with TURN over Tor
//!
//! This builds on the TURN protocol utilities from the `webrtc` crate and the
//! TURN-over-TCP client from the `turn-tcp-client` crate. Here we add logic
//! for managing multiple allocations and interoperating with onion-tunnel
//! features, presenting a high-level interface for sending and
//! receiving tunneled datagrams.
//!

use crate::{
    accounting::BandwidthCounter,
    config::TurnConfig,
    dns::{DnsCookies, LockedDnsCookies},
    isolation::OnionIsolationKey,
    runtime::OnionTunnelArtiRuntime,
    scaffolding::{ConnectionDetails, FailedConnectionDetails, UdpTunnelChoice, UdpTunnelContext},
    TunnelScaffolding,
};
use arti_client::{config::BoolOrAuto, DataReader, StreamPrefs, TorClient};
use smoltcp::wire::{IpAddress, IpEndpoint};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Instant,
};
use tokio::{
    sync::{
        mpsc::{self, error::TryRecvError},
        Notify,
    },
    task::JoinHandle,
};
use tor_geoip::CountryCode;
use turn_tcp_client::{
    allocation::{ChannelBindAction, TurnAllocation, TurnAllocationRead, TurnReaderSignal},
    channel::ChannelNumber,
    proto::{TurnTcpRead, TurnTcpWrite, REQUESTED_FAMILY_IPV4, REQUESTED_FAMILY_IPV6},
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UdpData {
    pub(crate) source: SocketAddr,
    pub(crate) dest: SocketAddr,
    pub(crate) data: Vec<u8>,
}

/// Hash key for one unique port mapping
///
/// Normally there is one port mapping per address, but this must also isolate
/// the mappings according to country code and circuit isolation key.
///
#[derive(Debug, Clone, PartialEq, Eq)]
struct UdpMappingKey {
    isolation: OnionIsolationKey,
    country_code: Option<CountryCode>,
    mapped_addr: SocketAddr,
}

impl Hash for UdpMappingKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.isolation.hash(state);
        match self.country_code {
            None => "".hash(state),
            Some(cc) => cc.get().hash(state),
        };
        self.mapped_addr.hash(state);
    }
}

/// Potential results from trying to send one UDP datagram
pub(crate) enum UdpTrySendResult {
    /// Datagram was queued successfully
    Accepted,
    /// Cannot accept the datagram, but a rejection should not be sent
    Dropped,
    /// Do not accept; the caller may send an ICMP rejection immediately
    Reject,
}

/// UDP tunnel, transporting datagrams via TURN-over-Tor
///
/// Each tunnel owns zero or more active TURN Allocations, which map
/// to virtual source addresses within the VPN.
///
pub(crate) struct UdpTunnel {
    recv_notify: Arc<Notify>,
    incoming_sender: mpsc::Sender<UdpData>,
    incoming_receiver: mpsc::Receiver<UdpData>,
    senders_by_app: HashMap<u64, HashMap<UdpMappingKey, mpsc::Sender<UdpData>>>,
}

impl UdpTunnel {
    /// Create the UDP tunnel subsystem
    ///
    /// Receivable datagrams are internally queued prior to a wakeup on recv_notify.
    /// Upon waking up, call try_recv() to get the next available datagram.
    ///
    pub(crate) fn new(recv_notify: Arc<Notify>) -> Self {
        let (incoming_sender, incoming_receiver) = mpsc::channel(RX_QUEUE_PER_TUNNEL);
        Self {
            recv_notify,
            incoming_sender,
            incoming_receiver,
            senders_by_app: HashMap::new(),
        }
    }

    /// Receive the next incoming UDP datagram if possible, without blocking
    pub(crate) fn try_recv(&mut self) -> Result<UdpData, TryRecvError> {
        self.incoming_receiver.try_recv()
    }

    /// Return a Sender for outgoing data with a specific mapped address.
    ///
    /// If the Sender does not exist yet, we immediately create a queue for
    /// this address and asynchronously establish a matching allocation.
    ///
    #[allow(clippy::too_many_arguments)]
    fn get_or_create_mapped_addr_sender<S: TunnelScaffolding>(
        &mut self,
        arti: &TorClient<OnionTunnelArtiRuntime<S>>,
        scaffolding: &Arc<S>,
        isolation: OnionIsolationKey,
        country_code: Option<CountryCode>,
        dns_cookies: &LockedDnsCookies,
        mapped_addr: &SocketAddr,
        dest_addr: &SocketAddr,
    ) -> Result<mpsc::Sender<UdpData>, UdpTrySendResult> {
        match self.senders_by_app.get(&isolation.app_id) {
            None => (),
            Some(senders) => match senders.get(&UdpMappingKey {
                isolation,
                country_code,
                mapped_addr: *mapped_addr,
            }) {
                None => (),
                Some(sender) => return Ok(sender.to_owned()),
            },
        }
        self.create_mapped_addr_sender(
            arti,
            scaffolding,
            isolation,
            country_code,
            dns_cookies,
            *mapped_addr,
            dest_addr,
        )
    }

    /// Start a new background task to create a Sender for one mapped address
    ///
    /// The scaffolding will be consulted to configure the new tunnel.
    /// It may reject tunneling, in which case we return a UdpTrySendResult
    /// without starting a background task.
    ///
    /// If there is already any Sender associated with the address, it is replaced.
    ///
    #[allow(clippy::too_many_arguments)]
    fn create_mapped_addr_sender<S: TunnelScaffolding>(
        &mut self,
        arti: &TorClient<OnionTunnelArtiRuntime<S>>,
        scaffolding: &Arc<S>,
        isolation: OnionIsolationKey,
        country_code: Option<CountryCode>,
        dns_cookies: &LockedDnsCookies,
        mapped_addr: SocketAddr,
        dest_addr: &SocketAddr,
    ) -> Result<mpsc::Sender<UdpData>, UdpTrySendResult> {
        let (sender, receiver) = mpsc::channel(TX_QUEUE_PER_ALLOCATION);
        let key = UdpMappingKey {
            isolation,
            country_code,
            mapped_addr,
        };
        let config = match scaffolding.udp_tunnel(&UdpTunnelContext {
            src: mapped_addr.into(),
            initial_dst: (*dest_addr).into(),
            isolation_key: isolation.app_id,
        }) {
            UdpTunnelChoice::Reject => return Err(UdpTrySendResult::Reject),
            UdpTunnelChoice::Turn(config) => config,
        };
        Self::launch_allocation_task(
            arti.clone(),
            Arc::clone(scaffolding),
            config,
            key.clone(),
            *dest_addr,
            dns_cookies.clone(),
            self.recv_notify.clone(),
            self.incoming_sender.clone(),
            receiver,
        );
        match self.senders_by_app.get_mut(&isolation.app_id) {
            None => {
                let mut senders = HashMap::new();
                senders.insert(key, sender.clone());
                self.senders_by_app.insert(isolation.app_id, senders);
            }
            Some(senders) => {
                senders.insert(key, sender.clone());
            }
        }
        Ok(sender)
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
    /// This per-allocation task waits for DNS resolution where necessary, to
    /// establish a bidirectional mapping between the fake generated IP addresses
    /// used within the tunnel and the external IP addresses we must use with
    /// the TURN relay.
    ///
    #[allow(clippy::too_many_arguments)]
    fn launch_allocation_task<S: TunnelScaffolding>(
        arti: TorClient<OnionTunnelArtiRuntime<S>>,
        scaffolding: Arc<S>,
        config: Arc<TurnConfig>,
        key: UdpMappingKey,
        dest_addr: SocketAddr,
        dns_cookies: LockedDnsCookies,
        recv_notify: Arc<Notify>,
        incoming_sender: mpsc::Sender<UdpData>,
        mut receiver: mpsc::Receiver<UdpData>,
    ) -> JoinHandle<()> {
        tokio::task::spawn(async move {
            tracing::debug!(
                "Beginning allocation task for mapping {:?}. Connecting to TURN server {:?}",
                key,
                config.tor_addr
            );

            let mut stream_prefs = StreamPrefs::new();

            // Isolate streams using OnionIsolationKey
            stream_prefs.set_isolation(key.isolation);

            // Connect to the TURN server using the same IP version as the tunneled UDP
            match key.mapped_addr {
                SocketAddr::V4(_) => {
                    stream_prefs.ipv4_preferred();
                }
                SocketAddr::V6(_) => {
                    stream_prefs.ipv6_preferred();
                }
            }

            // Restrict country code of the exit we use to connect to the TURN server
            if let Some(cc) = key.country_code {
                stream_prefs.exit_country(cc);
            }

            // The TURN server itself can be an onion address
            stream_prefs.connect_to_onion_services(BoolOrAuto::Explicit(true));

            let arti_stream = match arti
                .connect_with_prefs(config.tor_addr.clone(), &stream_prefs)
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!(
                        "Arti failure while connecting to TURN relay server, {:?}",
                        e
                    );
                    scaffolding.on_arti_failure(FailedConnectionDetails {
                        proxy_src: key.mapped_addr.into(),
                        proxy_dst: dest_addr.into(),
                        tor_dst: config.tor_addr.clone(),
                        isolation_key: key.isolation.app_id,
                        error: e,
                    });
                    return;
                }
            };

            tracing::debug!(
                "Connected to TURN server {:?}, for {:?}",
                config.tor_addr,
                key
            );
            scaffolding.on_established(ConnectionDetails {
                proxy_src: key.mapped_addr.into(),
                proxy_dst: dest_addr.into(),
                tor_dst: &config.tor_addr,
                isolation_key: key.isolation.app_id,
                tor_circuit: arti_stream.circuit(),
            });

            let counter = scaffolding.get_bandwidth_counter(key.isolation.app_id);

            // Complete the "Allocation" handshake, authenticating to the server if requested
            let (reader, writer) = arti_stream.split();
            let mut writer = TurnTcpWrite::new(writer);
            let mut reader = TurnTcpRead::new(reader);
            let addr_family = match dest_addr {
                SocketAddr::V4(_) => REQUESTED_FAMILY_IPV4,
                SocketAddr::V6(_) => REQUESTED_FAMILY_IPV6,
            };
            let mut alloc = match TurnAllocation::new(
                &mut writer,
                &mut reader,
                &config.auth,
                addr_family,
                Instant::now(),
            )
            .await
            {
                Ok(alloc) => {
                    tracing::debug!(
                        "UDP allocation for {:?} complete, relayed address is {:?}",
                        key,
                        alloc.relayed_address()
                    );
                    alloc
                }
                Err(e) => {
                    tracing::error!("Can't establish a TURN allocation, {:?}", e);
                    return;
                }
            };

            // Start the reader task, which consumes peer mappings and produces `TurnReaderSignal`s.
            // The peer mappings account for the TURN client's channel bindings as well as the fake IP addresses
            // created by the DNS subsystem.
            let (peer_map_sender, peer_map_receiver) = mpsc::channel(MAX_CHANNEL_BINDING_BACKLOG);
            let (signal_sender, mut signal_receiver) = mpsc::channel(MAX_READER_SIGNAL_BACKLOG);
            Self::launch_reader_task(
                reader,
                key.mapped_addr,
                IncomingDatagramSender {
                    recv_notify,
                    udp_sender: incoming_sender,
                },
                peer_map_receiver,
                signal_sender,
                counter.clone(),
            );

            // Keep a local memo for dns_cookies.get_resolved(), so we don't have to acquire the lock at every datagram
            let mut resolver_memo: HashMap<(Option<u64>, IpAddress), Option<IpAddress>> =
                Default::default();

            // Now handle incoming UdpData from the caller and signals from the reader task
            tracing::trace!("Starting write loop for {:?}", key);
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
                                // Look up the real IP address, using a memo to avoid excessive DnsCookies locking
                                let resolver_key: (Option<u64>, IpAddress) = (Some(key.isolation.app_id), udp_data.dest.ip().into());
                                let resolver_result = match resolver_memo.get(&resolver_key) {
                                    None => {
                                        let resolver_result = DnsCookies::get_resolved(&dns_cookies, &arti, resolver_key.0, &resolver_key.1).await;
                                        resolver_memo.insert(resolver_key, resolver_result);
                                        tracing::debug!("UDP from {:?} to {:?}, using real address {:?}", udp_data.source, udp_data.dest, resolver_result);
                                        resolver_result
                                    },
                                    Some(result) => result.to_owned()
                                };
                                match resolver_result {
                                    None => {
                                        tracing::debug!("Dropping outgoing UDP, can't determine real destination IP for {:?}", resolver_key);
                                    }
                                    Some(real_ip_addr) => {
                                        // Now that the real IP addr is known, pass it to the TURN client.
                                        // New bindings are propagated back to the reader using matching IP addresses.
                                        let real_dest = SocketAddr::new(real_ip_addr.into(), udp_data.dest.port());
                                        match alloc.send(&mut writer, Instant::now(), real_dest, &udp_data.data).await {
                                            Err(e) => {
                                                tracing::debug!("Error sending datagram in TURN client, {:?}", e);
                                                return;
                                             }
                                             Ok(status) => {
                                        // Report sent bandwidth
                                        if let Some(counter) = &counter {
                                            counter.on_tx(udp_data.data.len() as u64);
                                        }
                                        if let ChannelBindAction::Created = status.action {
                                            // Propagate new channel bindings to our other task
                                            if peer_map_sender.send((udp_data.dest, status.info.number)).await.is_err() {
                                                tracing::debug!("Ending TURN allocation because peer map channel closed");
                                                return;
                                            }
                                            // Report this to the scaffolding as a new destination address
                                            // TODO: Can't get tor_circuit from the writer half
                                            // scaffolding.on_established(ConnectionDetails {
                                            //     proxy_src: key.mapped_addr.into(),
                                            //     proxy_dst: udp_data.dest.into(),
                                            //     tor_dst: &config.tor_addr,
                                            //     isolation_key: key.isolation.app_id,
                                            //     tor_circuit: writer.inner().ctrl().circuit(),
                                            // });
                                        }
                                    }
                                }
                            }}}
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
    /// The task will live until the underlying TCP connection closes for any
    /// reason or the mapping expires. If additional datagrams are sent to its
    /// mapped address after the task has ended, it will be restarted.
    ///
    /// If the allocation handshake completes successfully, this launches
    /// a second task for the incoming datagram path before handling the
    /// outgoing datagram path.
    ///
    fn launch_reader_task(
        mut reader: TurnTcpRead<DataReader>,
        mapped_addr: SocketAddr,
        incoming_sender: IncomingDatagramSender,
        mut peer_map_receiver: mpsc::Receiver<(SocketAddr, ChannelNumber)>,
        signal_sender: mpsc::Sender<TurnReaderSignal>,
        counter: Option<Arc<BandwidthCounter>>,
    ) -> JoinHandle<()> {
        tokio::task::spawn(async move {
            let mut peer_map: HashMap<ChannelNumber, SocketAddr> = HashMap::new();
            tracing::trace!("Starting read loop for {:?}", mapped_addr);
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
                                if let Some(counter) = &counter {
                                    counter.on_rx(data.len() as u64);
                                }
                                incoming_sender
                                    .send(UdpData {
                                        source: *peer,
                                        dest: mapped_addr,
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

    /// Remove all active allocations
    ///
    /// Removes all references held to active allocations. The corresponding
    /// background tasks and Tor connections will end asynchronously.
    ///
    pub(crate) fn remove_all_allocations(&mut self) {
        self.senders_by_app.clear();
    }

    /// Remove allocations for a particular application
    ///
    /// This tears down all active UDP allocations. They will be recreated at the
    /// next outgoing datagram that requires an allocation.
    ///
    pub(crate) fn remove_allocations_for_app_id(&mut self, app_id: u64) {
        self.senders_by_app.remove(&app_id);
    }

    /// Try to dispatch an outgoing UDP datagram, but don't wait for buffer space.
    ///
    /// For every outgoing datagram, we synchronously determine the app isolation
    /// ID by using the source and destination address allocated at the current
    /// moment. If the app ID cannot be determined, we reject the packet.
    /// If the TunnelScaffolding cannot assign Turn parameters, we reject the packet.
    ///
    /// This also drops the packet if a queue fills up.
    /// If the queue does not yet exist, it is immediately created
    /// and the underlying allocation is established asynchronously.
    ///
    /// The supplied TorClient and TunnelScaffolding will be referenced by each
    /// allocation's background task.
    ///
    pub(crate) fn try_send<S: TunnelScaffolding>(
        &mut self,
        arti: &TorClient<OnionTunnelArtiRuntime<S>>,
        scaffolding: &Arc<S>,
        app_epochs: &HashMap<u64, u16>,
        global_epoch: u16,
        dns_cookies: &LockedDnsCookies,
        data: UdpData,
    ) -> UdpTrySendResult {
        tracing::trace!("Trying to send UDP datagram, {:?}", data);
        let proto_udp = 17;
        let app_id = match scaffolding.isolate(data.source.into(), data.dest.into(), proto_udp) {
            Ok(v) if v != 0 => v,
            _ => {
                // Try the search again using an unset destination
                // TODO: The scaffolding API could better account for un-connected sockets
                let unspecified = match data.source.ip() {
                    IpAddr::V4(_) => IpEndpoint::new(Ipv4Addr::UNSPECIFIED.into(), 0),
                    IpAddr::V6(_) => IpEndpoint::new(Ipv6Addr::UNSPECIFIED.into(), 0),
                };
                match scaffolding.isolate(data.source.into(), unspecified, proto_udp) {
                    Ok(v) => {
                        if v != 0 {
                            tracing::warn!("Scaffolding finds UDP isolation from {:?} to {:?} only when retrying search with unspecified destination",
                                data.source, data.dest);
                        }
                        v
                    }
                    Err(e) => {
                        tracing::error!(
                    "Dropping UDP from {:?} to {:?}, unable to determine app isolation ID, {:?}",
                    data.source,
                    data.dest,
                    e
                );
                        return UdpTrySendResult::Reject;
                    }
                }
            }
        };
        let country_code = scaffolding.locate(data.source.into(), data.dest.into(), app_id);
        let isolation = OnionIsolationKey {
            app_id,
            global_epoch,
            app_epoch: app_epochs.get(&app_id).copied().unwrap_or(0),
        };

        tracing::trace!(
            "Starting to send UDP datagram with isolation: {:?} country_code: {:?}",
            isolation,
            country_code,
        );
        let sender = match self.get_or_create_mapped_addr_sender(
            arti,
            scaffolding,
            isolation,
            country_code,
            dns_cookies,
            &data.source,
            &data.dest,
        ) {
            Ok(sender) => sender,
            Err(result) => return result,
        };
        match sender.try_send(data) {
            Ok(()) => UdpTrySendResult::Accepted,
            Err(mpsc::error::TrySendError::Full(_data)) => UdpTrySendResult::Dropped,
            Err(mpsc::error::TrySendError::Closed(data)) => {
                // The underlying task died and this sender is stale, try once more.
                match self.create_mapped_addr_sender(
                    arti,
                    scaffolding,
                    isolation,
                    country_code,
                    dns_cookies,
                    data.source,
                    &data.dest,
                ) {
                    Err(result) => result,
                    Ok(sender) => match sender.try_send(data) {
                        Ok(()) => UdpTrySendResult::Accepted,
                        Err(_) => UdpTrySendResult::Dropped,
                    },
                }
            }
        }
    }
}
