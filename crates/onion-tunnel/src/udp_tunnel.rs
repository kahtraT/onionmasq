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
use arti_client::{config::BoolOrAuto, DataReader, DataWriter, StreamPrefs, TorClient};
use smoltcp::wire::{IpAddress, IpEndpoint};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Instant,
};
use tokio::{
    sync::{mpsc, oneshot, Notify},
    task::JoinHandle,
};
use tor_geoip::CountryCode;
use turn_tcp_client::{
    allocation::{ChannelBindAction, TurnAllocation, TurnAllocationRead, TurnReaderSignal},
    channel::ChannelNumber,
    proto::{
        RequestedAddressFamily, TurnTcpRead, TurnTcpWrite, REQUESTED_FAMILY_IPV4,
        REQUESTED_FAMILY_IPV6,
    },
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

/// Potential results from trying to send one UDP datagram
pub(crate) enum UdpTrySendResult {
    /// Datagram was queued successfully
    Accepted,
    /// Cannot accept the datagram, but a rejection should not be sent
    Dropped,
    /// Do not accept; the caller may send an ICMP rejection immediately
    Reject,
}

/// Hash key for one pre-built allocation
///
/// Pre-built allocations are made before the actual mapped address or instigator
/// are known, for specific tunnel configurations. They are stored separately per
/// isolation ID (external to this struct) and they are additionally made unique
/// by country code and address family.
///
#[derive(Debug, PartialEq, Eq)]
struct PrebuiltAllocationHashKey {
    config: Arc<TurnConfig>,
    country_code: Option<CountryCode>,
    address_family: RequestedAddressFamily,
}

impl Hash for PrebuiltAllocationHashKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.config.hash(state);
        match &self.country_code {
            None => None,
            Some(cc) => Some(cc.get()),
        }
        .hash(state);
        self.address_family.0.hash(state);
    }
}

/// Hash key for one sender
///
/// Senders are unique per isolation key (external to this struct) as well
/// as country code and mapped address.
///
#[derive(Debug, Clone, PartialEq, Eq)]
struct SenderHashKey {
    country_code: Option<CountryCode>,
    mapped_addr: SocketAddr,
}

impl Hash for SenderHashKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.country_code {
            None => None,
            Some(cc) => Some(cc.get()),
        }
        .hash(state);
        self.mapped_addr.hash(state);
    }
}

/// Holds a ready-to-use prebuilt allocation or a slot where one is being prepared
enum PrebuiltAllocationSlot {
    Ready(AllocationReaderWriter),
    Pending(oneshot::Receiver<Result<AllocationReaderWriter, ()>>),
}

impl PrebuiltAllocationSlot {
    /// Start a new allocation asynchronously, returning a new Pending slot for it
    fn new<S: TunnelScaffolding>(context: NewAllocationContext<S>) -> Self {
        let (sender, receiver) = oneshot::channel();
        tokio::task::spawn(async move {
            let _ = sender.send(AllocationReaderWriter::new(&context).await);
        });
        PrebuiltAllocationSlot::Pending(receiver)
    }

    /// Start asynchronously refreshing an allocation that was previously ready
    ///
    fn refresh(&mut self) {
        let (sender, receiver) = oneshot::channel();
        match std::mem::replace(self, PrebuiltAllocationSlot::Pending(receiver)) {
            PrebuiltAllocationSlot::Ready(mut arw) => {
                tokio::task::spawn(async move {
                    let result = arw
                        .allocation
                        .refresh(&mut arw.writer, Instant::now())
                        .await;
                    let result = match result {
                        Ok(()) => Ok(arw),
                        Err(e) => {
                            tracing::warn!("Failed to refresh pre-built UDP allocation, {:?}", e);
                            Err(())
                        }
                    };
                    let _ = sender.send(result);
                });
            }
            other => *self = other,
        }
    }

    /// Maintain a list of allocations, removing any that are expired or disconnected
    ///
    /// Any allocation slots left in the Ready state should actually be usable.
    ///
    fn maintain_vec(vec: &mut Vec<PrebuiltAllocationSlot>, now: Instant) {
        vec.retain_mut(|slot| slot.retain_refreshed(now))
    }

    /// Maintain a list of allocations, and if one is Ready pop it from the list.
    ///
    fn maintain_vec_and_select(
        vec: &mut Vec<PrebuiltAllocationSlot>,
        now: Instant,
    ) -> Option<AllocationReaderWriter> {
        Self::maintain_vec(vec, now);
        let selected_index = vec.iter().enumerate().find_map(|(index, slot)| match slot {
            PrebuiltAllocationSlot::Pending(_) => None,
            PrebuiltAllocationSlot::Ready(_) => Some(index),
        });
        match selected_index {
            None => None,
            Some(index) => match vec.swap_remove(index) {
                PrebuiltAllocationSlot::Pending(_) => unreachable!(),
                PrebuiltAllocationSlot::Ready(ready) => Some(ready),
            },
        }
    }

    /// Check the allocation for expiry or completion, and begin a refresh if necessary
    ///
    /// Returns `true` if the allocation slot is still usable, making this function
    /// a useful predicate for `Vec::retain_mut`. If the allocation is not yet expired
    /// but needs to be refreshed, it will be taken out of the slot and asynchronously
    /// refreshed on a background task.
    ///
    fn retain_refreshed(&mut self, now: Instant) -> bool {
        if let PrebuiltAllocationSlot::Pending(rx) = self {
            match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    // Still waiting
                    return true;
                }
                Err(oneshot::error::TryRecvError::Closed) => {
                    // Task died while pending?
                    return false;
                }
                Ok(Err(())) => {
                    // Allocation failed, and the error was already reported
                    return false;
                }
                Ok(Ok(ready)) => {
                    *self = PrebuiltAllocationSlot::Ready(ready);
                }
            }
        }
        match self {
            PrebuiltAllocationSlot::Pending(_) => unreachable!(),
            PrebuiltAllocationSlot::Ready(arw) => {
                // Already expired? Lose it.
                if arw.allocation.timers().is_expired(now) {
                    return false;
                }
                // Exit without refresh if we don't need it yet
                if !arw.allocation.timers().needs_refresh(now) {
                    return true;
                }
            }
        }
        self.refresh();
        true
    }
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
    senders_by_app: HashMap<u64, HashMap<SenderHashKey, mpsc::Sender<UdpData>>>,
    prebuilt_by_app: HashMap<u64, HashMap<PrebuiltAllocationHashKey, Vec<PrebuiltAllocationSlot>>>,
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
            prebuilt_by_app: HashMap::new(),
        }
    }

    /// Receive the next incoming UDP datagram if possible, without blocking
    pub(crate) fn try_recv(&mut self) -> Result<UdpData, mpsc::error::TryRecvError> {
        self.incoming_receiver.try_recv()
    }

    /// Maintain our set of pre-built tunnels, creating or refreshing them as necessary
    ///
    /// This uses the supplied application ID, country code, and address family,
    /// and asks the scaffolding for a list of tunnel configurations.
    ///
    /// We synchronously remove tunnels that need work, and asynchronously
    /// handle new and refreshed prebuilt allocations in disposable background tasks.
    ///
    pub(crate) fn maintain_udp_prebuild<'a, 's, 'e, 'd, S: TunnelScaffolding>(
        &mut self,
        context: &UdpSendContext<'a, 's, 'e, 'd, S>,
        isolation_key: u64,
        country_code: Option<CountryCode>,
        address_family: RequestedAddressFamily,
    ) {
        let configurations = context.scaffolding.udp_prebuild(isolation_key);
        let unspecified_address = if address_family == REQUESTED_FAMILY_IPV6 {
            IpEndpoint::new(Ipv6Addr::UNSPECIFIED.into(), 0)
        } else {
            IpEndpoint::new(Ipv4Addr::UNSPECIFIED.into(), 0)
        };
        let instigator = TunnelInstigator {
            proxy_src: unspecified_address,
            proxy_dst: unspecified_address,
        };
        for (tunnel_choice, number_of_allocations_needed) in configurations {
            match tunnel_choice {
                UdpTunnelChoice::Reject => {
                    // Ignored in udp_prebuild() results
                }
                UdpTunnelChoice::Turn(config) => {
                    // Visit the list of prebuilt allocations matching this configuration
                    let mut prebuilt = self
                        .prebuilt_by_app
                        .entry(isolation_key)
                        .or_insert_with(HashMap::new)
                        .entry(PrebuiltAllocationHashKey {
                            config: config.clone(),
                            country_code: country_code.clone(),
                            address_family: RequestedAddressFamily(address_family.0),
                        })
                        .or_insert_with(Vec::new);

                    // Maintain each allocation in this list, removing if it's done for
                    PrebuiltAllocationSlot::maintain_vec(&mut prebuilt, Instant::now());

                    // Add more allocations if needed to reach the requested number
                    while number_of_allocations_needed > prebuilt.len() {
                        tracing::debug!("Starting to pre-build a UDP allocation for app_id {:?}, cc {:?}, address family {:?}",
                            isolation_key, country_code, address_family);
                        prebuilt.push(PrebuiltAllocationSlot::new(NewAllocationContext {
                            arti: context.arti.clone(),
                            scaffolding: context.scaffolding.clone(),
                            config: config.clone(),
                            isolation: context.onion_isolation_key(isolation_key),
                            country_code: country_code.clone(),
                            address_family: RequestedAddressFamily(address_family.0),
                            instigator: instigator.clone(),
                        }));
                    }
                }
            }
        }
    }

    /// Remove all active allocations
    ///
    /// Removes all references held to active allocations. The corresponding
    /// background tasks and Tor connections will end asynchronously.
    ///
    pub(crate) fn remove_all_allocations(&mut self) {
        self.senders_by_app.clear();
        self.prebuilt_by_app.clear();
    }

    /// Remove allocations for a particular application
    ///
    /// This tears down all active UDP allocations. They will be recreated at the
    /// next outgoing datagram that requires an allocation.
    ///
    pub(crate) fn remove_allocations_for_app_id(&mut self, app_id: u64) {
        self.senders_by_app.remove(&app_id);
        self.prebuilt_by_app.remove(&app_id);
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
    pub(crate) fn try_send<'a, 's, 'e, 'd, S: TunnelScaffolding>(
        &mut self,
        context: &UdpSendContext<'a, 's, 'e, 'd, S>,
        data: UdpData,
    ) -> UdpTrySendResult {
        tracing::trace!("Trying to send UDP datagram, {:?}", data);

        // Look up app ID and country code, necessary to locate the proper already-open tunnel
        let app_id = match context.isolate(&data) {
            Ok(app_id) => app_id,
            Err(()) => return UdpTrySendResult::Reject,
        };
        let country_code = context
            .scaffolding
            .locate(data.source.into(), data.dest.into(), app_id);
        let mapped_addr = data.source;
        tracing::trace!(
            "Starting to send UDP datagram with app_id: {:?} country_code: {:?} mapped_addr: {:?}",
            app_id,
            country_code,
            mapped_addr,
        );

        // Is there already a cached sender?
        // This is the fast path.
        // Fall through and retain the UdpData if there is none or it was stale.
        let data = match self
            .senders_by_app
            .get(&app_id)
            .and_then(|app_senders| {
                app_senders.get(&SenderHashKey {
                    country_code,
                    mapped_addr,
                })
            })
            .and_then(|sender| Some(sender.to_owned()))
        {
            None => data,
            Some(sender) => match sender.try_send(data) {
                Ok(()) => return UdpTrySendResult::Accepted,
                Err(mpsc::error::TrySendError::Full(_)) => return UdpTrySendResult::Dropped,
                Err(mpsc::error::TrySendError::Closed(data)) => data,
            },
        };

        // Prepare to set up a new sender, using a new or pre-built allocation.
        // We'll need to determine the specific UDP tunnel configuration.
        let tunnel_context = UdpTunnelContext {
            src: data.source.into(),
            initial_dst: data.dest.into(),
            isolation_key: app_id,
        };
        let config = match context.scaffolding.udp_tunnel(&tunnel_context) {
            UdpTunnelChoice::Reject => return UdpTrySendResult::Reject,
            UdpTunnelChoice::Turn(config) => config,
        };
        let address_family = match &mapped_addr {
            SocketAddr::V4(_) => REQUESTED_FAMILY_IPV4,
            SocketAddr::V6(_) => REQUESTED_FAMILY_IPV6,
        };
        let instigator = TunnelInstigator {
            proxy_src: data.source.clone().into(),
            proxy_dst: data.dest.clone().into(),
        };
        let prebuilt_key = PrebuiltAllocationHashKey {
            config: config.clone(),
            country_code,
            address_family: RequestedAddressFamily(address_family.0),
        };
        let isolation = context.onion_isolation_key(app_id);
        let alloc_context = NewAllocationContext {
            arti: context.arti.clone(),
            scaffolding: context.scaffolding.clone(),
            config,
            isolation,
            country_code,
            address_family,
            instigator,
        };

        // Check the prebuilt allocations that would match, and if any is usable adopt it now
        let now = Instant::now();
        let allocation = self
            .prebuilt_by_app
            .get_mut(&app_id)
            .and_then(|app_prebuilt| app_prebuilt.get_mut(&prebuilt_key))
            .and_then(|vec| PrebuiltAllocationSlot::maintain_vec_and_select(vec, now));

        // Launch the allocation, don't wait for it to finish
        let (sender, receiver) = mpsc::channel(TX_QUEUE_PER_ALLOCATION);
        alloc_context.launch_allocation_task(
            allocation,
            context.dns_cookies.clone(),
            self.recv_notify.clone(),
            mapped_addr,
            self.incoming_sender.clone(),
            receiver,
        );

        // Store the sender for future use
        self.senders_by_app
            .entry(app_id)
            .or_insert_with(HashMap::new)
            .insert(
                SenderHashKey {
                    country_code,
                    mapped_addr,
                },
                sender.clone(),
            );

        match sender.try_send(data) {
            Ok(()) => UdpTrySendResult::Accepted,
            Err(_) => UdpTrySendResult::Dropped,
        }
    }
}

/// Proxy source and destination to report to Scaffolding as the instigator for a UDP tunnel
#[derive(Debug, Clone, PartialEq, Eq)]
struct TunnelInstigator {
    proxy_src: IpEndpoint,
    proxy_dst: IpEndpoint,
}

/// Context necessary to send on a `UdpTunnel`
pub(crate) struct UdpSendContext<'a, 's, 'e, 'd, S: TunnelScaffolding> {
    pub(crate) arti: &'a TorClient<OnionTunnelArtiRuntime<S>>,
    pub(crate) scaffolding: &'s Arc<S>,
    pub(crate) app_epochs: &'e HashMap<u64, u16>,
    pub(crate) global_epoch: u16,
    pub(crate) dns_cookies: &'d LockedDnsCookies,
}

impl<'a, 's, 'e, 'd, S: TunnelScaffolding> UdpSendContext<'a, 's, 'e, 'd, S> {
    /// Determine the app isolation ID for a still-alive UDP socket.
    ///
    /// Logs failures.
    ///
    fn isolate(&self, data: &UdpData) -> Result<u64, ()> {
        let proto_udp = 17;
        match self
            .scaffolding
            .isolate(data.source.into(), data.dest.into(), proto_udp)
        {
            Ok(v) if v != 0 => Ok(v),
            _ => {
                // Try the search again using an unset destination
                // TODO: The scaffolding API could better account for un-connected sockets
                let unspecified = match data.source.ip() {
                    IpAddr::V4(_) => IpEndpoint::new(Ipv4Addr::UNSPECIFIED.into(), 0),
                    IpAddr::V6(_) => IpEndpoint::new(Ipv6Addr::UNSPECIFIED.into(), 0),
                };
                match self
                    .scaffolding
                    .isolate(data.source.into(), unspecified, proto_udp)
                {
                    Ok(v) => {
                        if v != 0 {
                            tracing::warn!("Scaffolding finds UDP isolation from {:?} to {:?} only when retrying search with unspecified destination",
                            data.source, data.dest);
                        }
                        Ok(v)
                    }
                    Err(e) => {
                        tracing::error!(
                "Dropping UDP from {:?} to {:?}, unable to determine app isolation ID, {:?}",
                data.source,
                data.dest,
                e
            );
                        Err(())
                    }
                }
            }
        }
    }

    fn onion_isolation_key(&self, app_id: u64) -> OnionIsolationKey {
        OnionIsolationKey {
            app_id,
            global_epoch: self.global_epoch,
            app_epoch: self.app_epochs.get(&app_id).copied().unwrap_or(0),
        }
    }
}

/// Context necessary to create new allocations
struct NewAllocationContext<S: TunnelScaffolding> {
    arti: TorClient<OnionTunnelArtiRuntime<S>>,
    scaffolding: Arc<S>,
    config: Arc<TurnConfig>,
    isolation: OnionIsolationKey,
    country_code: Option<CountryCode>,
    address_family: RequestedAddressFamily,
    instigator: TunnelInstigator,
}

impl<S: TunnelScaffolding> NewAllocationContext<S> {
    /// Start a background task for managingerror! one TURN allocation
    ///
    /// Uses the provided existing allocation, or creates a new one if None.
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
    fn launch_allocation_task(
        self,
        allocation: Option<AllocationReaderWriter>,
        dns_cookies: LockedDnsCookies,
        recv_notify: Arc<Notify>,
        mapped_addr: SocketAddr,
        incoming_sender: mpsc::Sender<UdpData>,
        mut receiver: mpsc::Receiver<UdpData>,
    ) -> JoinHandle<()> {
        tokio::task::spawn(async move {
            let AllocationReaderWriter {
                mut allocation,
                reader,
                mut writer,
            } = match allocation {
                Some(prebuilt) => {
                    tracing::debug!(
                        "Adopting prebuilt allocation for {:?} {:?}, connected to TURN server {:?}",
                        self.isolation,
                        self.instigator,
                        self.config.tor_addr
                    );
                    prebuilt
                }
                None => {
                    tracing::debug!(
                        "Starting new allocation for {:?} {:?}, connecting to TURN server {:?}",
                        self.isolation,
                        self.instigator,
                        self.config.tor_addr
                    );
                    match AllocationReaderWriter::new(&self).await {
                        Ok(v) => v,
                        Err(_already_logged) => return,
                    }
                }
            };

            let counter = self
                .scaffolding
                .get_bandwidth_counter(self.isolation.app_id);

            // Start the reader task, which consumes peer mappings and produces `TurnReaderSignal`s.
            // The peer mappings account for the TURN client's channel bindings as well as the fake IP addresses
            // created by the DNS subsystem.
            let (peer_map_sender, peer_map_receiver) = mpsc::channel(MAX_CHANNEL_BINDING_BACKLOG);
            let (signal_sender, mut signal_receiver) = mpsc::channel(MAX_READER_SIGNAL_BACKLOG);
            Self::launch_reader_task(
                reader,
                mapped_addr,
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
            tracing::trace!(
                "Starting write loop for {:?} {:?}",
                self.isolation,
                self.instigator
            );
            loop {
                tokio::select! {
                    signal = signal_receiver.recv() => {
                        match signal {
                            Some(signal) => {
                                tracing::trace!("Handling signal in TURN client");
                                if let Err(e) = allocation.handle_signal(signal, Instant::now()) {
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
                                let resolver_key: (Option<u64>, IpAddress) = (Some(self.isolation.app_id), udp_data.dest.ip().into());
                                let resolver_result = match resolver_memo.get(&resolver_key) {
                                    None => {
                                        let resolver_result = DnsCookies::get_resolved(&dns_cookies, &self.arti, resolver_key.0, &resolver_key.1).await;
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
                                        match allocation.send(&mut writer, Instant::now(), real_dest, &udp_data.data).await {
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
                                            //     proxy_src: self.instigator.proxy_src,
                                            //     proxy_dst: self.instigator.proxy_dst,
                                            //     tor_dst: &self.tor_addr,
                                            //     isolation_key: self.isolation.app_id,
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
}

/// Pre-built Turn allocation stored with its reader and writer
///
/// Live allocations aren't stored like this, since the individual pieces
/// become owned by different tasks. These pre-built allocations stay inactive
/// unless they are being refreshed.
///
struct AllocationReaderWriter {
    allocation: TurnAllocation,
    reader: TurnTcpRead<DataReader>,
    writer: TurnTcpWrite<DataWriter>,
}

impl AllocationReaderWriter {
    /// Create a new connection and TurnAllocation from a NewAllocationContext
    ///
    /// Successes and failures are reported to the Scaffolding.
    ///
    /// On success, returns the TurnAllocation as well as the separate
    /// TurnTcpRead and TurnTcpWrite instances for the connection,
    /// as a AllocationReaderWriter.
    ///
    async fn new<S: TunnelScaffolding>(
        context: &NewAllocationContext<S>,
    ) -> Result<AllocationReaderWriter, ()> {
        let mut stream_prefs = StreamPrefs::new();
        stream_prefs.connect_to_onion_services(BoolOrAuto::Explicit(true));
        stream_prefs.set_isolation(context.isolation);
        if context.address_family == REQUESTED_FAMILY_IPV4 {
            stream_prefs.ipv4_preferred();
        }
        if context.address_family == REQUESTED_FAMILY_IPV6 {
            stream_prefs.ipv6_preferred();
        }
        if let Some(cc) = context.country_code {
            stream_prefs.exit_country(cc);
        }

        let arti_stream = match context
            .arti
            .connect_with_prefs(context.config.tor_addr.clone(), &stream_prefs)
            .await
        {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(
                    "Arti failure while connecting to TURN relay server, {:?}",
                    e
                );
                context
                    .scaffolding
                    .on_arti_failure(FailedConnectionDetails {
                        proxy_src: context.instigator.proxy_src,
                        proxy_dst: context.instigator.proxy_dst,
                        tor_dst: context.config.tor_addr.clone(),
                        isolation_key: context.isolation.app_id,
                        error: e,
                    });
                return Err(());
            }
        };
        tracing::debug!(
            "Connected to TURN server {:?}, for {:?} {:?}",
            context.config.tor_addr,
            context.isolation,
            context.instigator
        );
        context.scaffolding.on_established(ConnectionDetails {
            proxy_src: context.instigator.proxy_src,
            proxy_dst: context.instigator.proxy_dst,
            tor_dst: &context.config.tor_addr,
            isolation_key: context.isolation.app_id,
            tor_circuit: arti_stream.circuit(),
        });

        // Complete the "Allocation" handshake, authenticating to the server if requested
        let (reader, writer) = arti_stream.split();
        let mut reader = TurnTcpRead::new(reader);
        let mut writer = TurnTcpWrite::new(writer);
        match TurnAllocation::new(
            &mut reader,
            &mut writer,
            &context.config.auth,
            RequestedAddressFamily(context.address_family.0),
            Instant::now(),
        )
        .await
        {
            Ok(allocation) => {
                tracing::debug!(
                    "UDP allocation for {:?} {:?} complete, relayed address is {:?}",
                    context.isolation,
                    context.instigator,
                    allocation.relayed_address()
                );
                Ok(Self {
                    allocation,
                    reader,
                    writer,
                })
            }
            Err(e) => {
                tracing::error!(
                    "Can't establish a TURN allocation for {:?} {:?}, {:?}",
                    context.isolation,
                    context.instigator,
                    e
                );
                Err(())
            }
        }
    }
}
