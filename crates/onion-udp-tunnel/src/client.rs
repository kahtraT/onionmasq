//! A TURN client suited to the UDP tunnel's needs

use crate::auth::TurnAuth;
use crate::data::{UdpDataHandler, UdpTunnelData};
use crate::error::UdpTunnelError;
use crate::proto::{
    turn_allocate, turn_bind, turn_refresh, unsuccessful_transaction_error, TurnMessageOwned,
    TurnSession, TurnTcpRead, TurnTcpWrite,
};
use arti_client::{DataReader, DataStream, DataWriter};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use stun::attributes::ATTR_NONCE;
use stun::error_code::{ErrorCodeAttribute, CODE_STALE_NONCE};
use stun::message::{Getter, Message, CLASS_ERROR_RESPONSE, CLASS_SUCCESS_RESPONSE};
use stun::textattrs::{Nonce, TextAttribute};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use turn::proto::channum::{ChannelNumber, MAX_CHANNEL_NUMBER, MIN_CHANNEL_NUMBER};
use turn::proto::lifetime::Lifetime;
use turn::proto::relayaddr::RelayedAddress;

/// Maximum number of binding requests we will issue between received ChannelData messages
const MAX_CHANNEL_BINDING_BACKLOG: usize = 256;

/// Maximum number of [`TurnReaderSignals`] that will be queued between outgoing [`UdpTunnelData`] messages
const MAX_READER_SIGNAL_BACKLOG: usize = 64;

/// RFC8656 says bindings last for 10 minutes. Refresh at half that interval.
const BINDING_REFRESH_INTERVAL: Duration = Duration::from_secs(60 * 5);

/// Refresh interval for allocations, depending on the server-provided lifetime
fn allocation_refresh_interval(lifetime: Duration) -> Duration {
    lifetime / 2
}

/// Channel binding info, to be stored per-SocketAddr
#[derive(Clone, Debug)]
struct ChannelInfo {
    channel_number: ChannelNumber,
    refresh_at_time: Instant,
}

/// Infrequent signals to be sent from the reader task back to the TurnClient
enum TurnReaderSignal {
    NonceChanged(Nonce),
}

/// Allocation timestamps used by the TURN-over-TCP client
struct AllocationTimers {
    expire_at_time: Instant,
    refresh_at_time: Instant,
}

impl AllocationTimers {
    fn from_allocation_reply(now: Instant, message: &Message) -> Result<Self, UdpTunnelError> {
        let mut lifetime: Lifetime = Default::default();
        lifetime.get_from(message)?;
        Ok(AllocationTimers {
            expire_at_time: now + lifetime.0,
            refresh_at_time: now + allocation_refresh_interval(lifetime.0),
        })
    }
}

/// TURN-over-TCP client
///
/// One instance exists per TURN-over-TCP connection, and per allocation.
///
/// Note that `turn::client::Client` also exists, but with somewhat different
/// goals when it comes to dispatching incoming messages. This implementation
/// dispatches all incoming datagrams to a single mpsc queue using a
/// configurable mapped address for each TURN allocation.
///
pub(super) struct TurnClient {
    writer: TurnTcpWrite<DataWriter>,
    allocation_timers: AllocationTimers,
    allocation_reply: Message,
    auth_session: Option<TurnSession>,
    signal_receiver: mpsc::Receiver<TurnReaderSignal>,
    channel_binding_sender: mpsc::Sender<(ChannelNumber, SocketAddr)>,
    channels_by_addr: HashMap<SocketAddr, ChannelInfo>,
    next_unused_channel: ChannelNumber,
}

impl TurnClient {
    /// Open a new TURN client for a DataStream
    ///
    /// This performs authentication and begins allocation before returning.
    /// Returns before the allocation reply has been seen, so failures may be
    /// noticed asynchronously.
    ///
    /// Auth and other allocation failures will result in an Error during `send`.
    /// Early bindings may sometimes fail by racing with the completion of
    /// the allocation; in this event, bindings are automatically retried.
    ///
    pub(super) async fn new<H: UdpDataHandler + Sync + Send + 'static>(
        stream: DataStream,
        auth: &TurnAuth,
        mapped_address: SocketAddr,
        incoming_handler: H,
    ) -> Result<Self, UdpTunnelError> {
        let (reader, writer) = stream.split();
        let mut reader = TurnTcpRead::new(reader);
        let mut writer = TurnTcpWrite::new(writer);

        // "Allocation" is a handshake with the server which authenticates
        // and asks for an UDP port to be reserved on the relay.
        let (allocation_reply, auth_session) =
            turn_allocate(&mut writer, &mut reader, auth).await?;
        if allocation_reply.typ.class != CLASS_SUCCESS_RESPONSE {
            return Err(unsuccessful_transaction_error(&allocation_reply));
        }

        let allocation_timers =
            AllocationTimers::from_allocation_reply(Instant::now(), &allocation_reply)?;

        // Start the reader task which handles incoming data on this stream.
        //
        // Its main job is to dispatch incoming datagrams using a channel
        // binding map updated via messages on channel_binding_sender.
        // In some exceptional situations it will also generate outgoing
        // [`TurnReaderSignal`] messages.
        //
        let (signal_sender, signal_receiver) = mpsc::channel(MAX_READER_SIGNAL_BACKLOG);
        let (channel_binding_sender, channel_binding_receiver) =
            mpsc::channel(MAX_CHANNEL_BINDING_BACKLOG);
        Self::launch_reader_task(
            reader,
            mapped_address,
            channel_binding_receiver,
            incoming_handler,
            signal_sender,
        );

        let result = Self {
            writer,
            allocation_timers,
            allocation_reply,
            auth_session,
            signal_receiver,
            channel_binding_sender,
            channels_by_addr: HashMap::new(),
            next_unused_channel: ChannelNumber(MIN_CHANNEL_NUMBER),
        };

        log::debug!(
            "TURN Allocation {} auth, relayed address {:?}",
            if result.auth_session.is_some() {
                "with"
            } else {
                "without"
            },
            result.relayed_address()
        );

        Ok(result)
    }

    /// Send a datagram to an arbitrary peer address.
    ///
    /// This always uses ChannelData, allocating a new ID when needed.
    ///
    pub(super) async fn send(
        &mut self,
        peer: SocketAddr,
        data: &[u8],
    ) -> Result<(), UdpTunnelError> {
        log::trace!("turn client, send to {:?}, {:?}", peer, data);
        let now = Instant::now();

        // Act on signals from the reader.
        // This includes updates to the Nonce, needed by allocation refresh below.
        while let Ok(signal) = self.signal_receiver.try_recv() {
            self.handle_reader_signal(signal)?;
        }

        // Act on allocation expiry or refresh timestamps as necessary
        if now >= self.allocation_timers.expire_at_time {
            return Err(UdpTunnelError::AllocationExpired);
        }
        if now >= self.allocation_timers.refresh_at_time {
            self.refresh_allocation().await?;
        }

        // Create and refresh channel bindings as needed
        let channel_info = self.channels_by_addr.get(&peer).cloned();
        let channel_number = match channel_info {
            // New binding
            None => self.bind(peer).await?,
            // Existing binding, refresh if necessary
            Some(ChannelInfo {
                channel_number,
                refresh_at_time,
            }) => {
                if now >= refresh_at_time {
                    self.refresh_binding(channel_number, peer).await?;
                }
                channel_number
            }
        };

        self.writer.write_channel_data(channel_number, data).await?;
        Ok(())
    }

    /// Handle a TurnReaderSignal that's arrived from the reader task
    ///
    /// This is where we get notified to rotate our authorization Nonce,
    /// and asynchronous replies to our Allocate transaction.
    ///
    fn handle_reader_signal(&mut self, signal: TurnReaderSignal) -> Result<(), UdpTunnelError> {
        match signal {
            // Save the new nonce, and expire the allocation and
            // all bindings so we can retry whatever caused this error.
            TurnReaderSignal::NonceChanged(nonce) => {
                if let Some(session) = &mut self.auth_session {
                    session.nonce = nonce;
                }
                self.begin_refresh_all(Instant::now());
                Ok(())
            }
        }
    }

    /// Return the allocation's relayed address, if it is known
    ///
    /// This will be the "externally" reachable address if the TURN server
    /// is not behind any additional layers of NAT.
    ///
    /// Returns None if the allocation reply did not contain a relayed address.
    ///
    pub(super) fn relayed_address(&self) -> Option<SocketAddr> {
        let mut attr = RelayedAddress::default();
        match attr.get_from(&self.allocation_reply) {
            Err(_) => None,
            Ok(()) => Some(SocketAddr::new(attr.ip, attr.port)),
        }
    }

    /// Start trying to refresh the allocation and all bindings
    ///
    fn begin_refresh_all(&mut self, now: Instant) {
        self.allocation_timers.refresh_at_time = now;
        self.begin_refresh_bindings(now);
    }

    /// Start trying to refresh all bindings
    ///
    /// This updates timestamps but doesn't actually send any messages yet.
    /// Refreshes will take place the next time we send datagrams.
    ///
    fn begin_refresh_bindings(&mut self, now: Instant) {
        for channel_info in self.channels_by_addr.values_mut() {
            channel_info.refresh_at_time = now;
        }
    }

    /// Reserve a new ChannelNumber
    ///
    /// We might as well reserve them sequentially.
    /// It's simpler, and a random order wouldn't provide any benefits here.
    ///
    /// TODO: In this implementation we don't yet ever recycle channel numbers.
    ///       If allocations are extremely long-lived it is possible we would
    ///       run out of channel numbers even without having too many peers.
    ///       We could fix this by perhaps occasionally sweeping expired channel
    ///       numbers and setting those IDs aside for reuse.
    ///
    fn reserve_channel(&mut self) -> Result<ChannelNumber, UdpTunnelError> {
        let result = self.next_unused_channel;
        if result.0 <= MAX_CHANNEL_NUMBER {
            self.next_unused_channel = ChannelNumber(result.0 + 1);
            Ok(result)
        } else {
            Err(UdpTunnelError::TooManyPeers)
        }
    }

    /// Refresh the allocation, and update the associated timestamps
    ///
    /// This doesn't actually want to block until the response is received.
    /// Timestamps are calculated using the original allocation interval,
    /// not the refresh reply.
    ///
    async fn refresh_allocation(&mut self) -> Result<(), UdpTunnelError> {
        log::debug!("refreshing allocation");
        turn_refresh(&mut self.writer, &self.auth_session).await?;
        self.allocation_timers =
            AllocationTimers::from_allocation_reply(Instant::now(), &self.allocation_reply)?;
        Ok(())
    }

    /// Create a new STUN channel binding using the next available number
    ///
    /// This registers the binding locally and for the reader task, and
    /// it sends a message to request the binding. We do not wait to hear
    /// back from the server, but we assume that the ordered TCP stream will
    /// allow us to immediately send messages that depend on the existence of
    /// the new binding.
    ///
    async fn bind(&mut self, peer: SocketAddr) -> Result<ChannelNumber, UdpTunnelError> {
        let channel_number = self.reserve_channel()?;
        log::debug!("establishing a new channel binding on {:?}", channel_number);
        self.channel_binding_sender
            .send((channel_number, peer))
            .await?;
        self.refresh_binding(channel_number, peer).await?;
        Ok(channel_number)
    }

    /// Refresh a STUN channel binding for an existing peer
    async fn refresh_binding(
        &mut self,
        channel_number: ChannelNumber,
        peer: SocketAddr,
    ) -> Result<(), UdpTunnelError> {
        log::debug!(
            "channel binding refresh, {:?} -> {:?}",
            channel_number,
            peer
        );
        self.channels_by_addr.insert(
            peer,
            ChannelInfo {
                channel_number,
                refresh_at_time: Instant::now() + BINDING_REFRESH_INTERVAL,
            },
        );
        turn_bind(&mut self.writer, &self.auth_session, channel_number, peer).await?;
        Ok(())
    }

    /// Launch a task which dispatches incoming messages for one TURN-over-TCP connection
    ///
    /// A channel receiver provides updates about channel number bindings.
    /// This receiver is drained just before decoding each received ChannelData message.
    ///
    fn launch_reader_task<H: UdpDataHandler + Sync + Send + 'static>(
        mut reader: TurnTcpRead<DataReader>,
        mapped_address: SocketAddr,
        mut channel_binding_receiver: mpsc::Receiver<(ChannelNumber, SocketAddr)>,
        incoming_handler: H,
        signal_sender: mpsc::Sender<TurnReaderSignal>,
    ) -> JoinHandle<Result<(), UdpTunnelError>> {
        tokio::task::spawn(async move {
            let mut incoming_handler = incoming_handler;
            let mut channel_binding_map: HashMap<ChannelNumber, SocketAddr> = HashMap::new();
            loop {
                match reader.read().await? {
                    TurnMessageOwned::ChannelData(channel_number, data) => {
                        log::trace!(
                            "TURN reader found {} bytes of data for {:?}",
                            data.len(),
                            channel_number
                        );

                        // Update the channel binding map
                        while let Ok((channel_number, peer_addr)) =
                            channel_binding_receiver.try_recv()
                        {
                            channel_binding_map.insert(channel_number, peer_addr);
                        }

                        // Pass incoming ChannelData along to incoming_data_sender if an address mapping exists
                        if let Some(peer_addr) = channel_binding_map.get(&channel_number) {
                            let peer_addr = *peer_addr;
                            incoming_handler
                                .send(UdpTunnelData {
                                    peer_addr,
                                    local_mapped_addr: mapped_address,
                                    data,
                                })
                                .await;
                        }
                    }
                    TurnMessageOwned::Stun(message) => {
                        log::trace!("TURN reader found message, {:?}", message);
                        let mut error_code = ErrorCodeAttribute::default();
                        let mut nonce = TextAttribute {
                            attr: ATTR_NONCE,
                            ..Default::default()
                        };

                        if message.typ.class == CLASS_SUCCESS_RESPONSE {
                            // Successful asynchronous transaction
                        } else if message.typ.class == CLASS_ERROR_RESPONSE
                            && error_code.get_from(&message).is_ok()
                            && error_code.code == CODE_STALE_NONCE
                            && nonce.get_from(&message).is_ok()
                        {
                            // It's a "stale nonce" error.
                            // Authentication nonces expire, and this is how we get notified of the change
                            log::debug!("TURN authentication nonce has changed");
                            let _ = signal_sender
                                .send(TurnReaderSignal::NonceChanged(nonce))
                                .await;
                        } else if message.typ.class == CLASS_ERROR_RESPONSE {
                            // Any other error should be an asynchronous response to some transaction
                            // we never explicitly waited for, like a binding or a refresh.
                            // These are logged but we can't otherwise handle them.
                            unsuccessful_transaction_error(&message);
                        } else {
                            // Other unexpected messages. Could be a request going
                            // the wrong direction, or a data indication we didn't ask
                            // for. In any case this means something is seriously wrong.
                            log::warn!("STUN message with unexpected class, {:?}", message);
                        }
                    }
                }
            }
        })
    }
}
