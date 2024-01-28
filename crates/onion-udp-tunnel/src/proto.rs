//! Additional protocol support for TURN-over-TCP

use crate::auth::TurnAuth;
use crate::error::UdpTunnelError;
use futures_util::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use std::marker::Unpin;
use std::net::SocketAddr;
use stun::attributes::{ATTR_NONCE, ATTR_REALM, ATTR_USERNAME};
use stun::integrity::MessageIntegrity;
use stun::message::{
    Getter, Message, MessageType, Setter, CLASS_REQUEST, CLASS_SUCCESS_RESPONSE,
    METHOD_CHANNEL_BIND,
};
use stun::textattrs::{Nonce, Realm, Username};
use turn::proto::channum::ChannelNumber;
use turn::proto::lifetime::Lifetime;
use turn::proto::peeraddr::PeerAddress;
use turn::proto::relayaddr::RelayedAddress;
use turn::proto::reqtrans::RequestedTransport;
use turn::proto::PROTO_UDP;

/// Owned message type, either a STUN Message or a TURN ChannelData.
///
/// Messages are stored as a single raw Vec, to match the underlying type used
/// by the `stun` crate. ChannelData are stored with their datagram contents
/// in a separate Vec from the associated header data, so the datagram may be
/// routed by upper layers without additional copies made.
pub(super) enum TurnMessageOwned {
    Stun(Message),
    ChannelData(ChannelNumber, Vec<u8>),
}

pub(crate) const CHANNEL_DATA_HEADER_SIZE: usize = 4;
const CHANNEL_DATA_ALIGN: usize = 4;

/// Writer for TURN-over-TCP protocol, implemented over any `AsyncWrite`
pub(super) struct TurnTcpWrite<T>(pub(super) T);

impl<T: AsyncWrite + Unpin> TurnTcpWrite<T> {
    /// Send and flush one Udp
    /// Send and flush one STUN message
    pub(super) async fn write_stun(&mut self, msg: &Message) -> Result<(), UdpTunnelError> {
        self.0.write_all(&msg.raw).await?;
        self.0.flush().await?;
        Ok(())
    }

    /// Send ChannelData
    pub(super) async fn write_channel_data(
        &mut self,
        number: ChannelNumber,
        data: &[u8],
    ) -> Result<(), UdpTunnelError> {
        log::trace!("writing {} bytes to {:?}", data.len(), number);
        let data_len: u16 = data
            .len()
            .try_into()
            .map_err(|_| UdpTunnelError::DatagramTooLarge)?;
        self.0.write_all(&number.0.to_be_bytes()).await?;
        self.0.write_all(&data_len.to_be_bytes()).await?;
        self.0.write_all(&data).await?;
        self.write_padding_for_channel_data(data_len).await?;
        self.0.flush().await?;
        Ok(())
    }

    /// Write up to 3 zero bytes to bring a `ChannelData` message to the next alignment boundary
    async fn write_padding_for_channel_data(
        &mut self,
        data_len: u16,
    ) -> Result<(), UdpTunnelError> {
        let misalignment = (data_len as usize) % CHANNEL_DATA_ALIGN;
        if misalignment != 0 {
            self.0
                .write_all(&[0u8; CHANNEL_DATA_ALIGN][misalignment..CHANNEL_DATA_ALIGN])
                .await?;
        }
        Ok(())
    }
}

/// Reader for TURN-over-TCP, implemented over any `AsyncRead`
pub(super) struct TurnTcpRead<T>(pub(super) T);

impl<T: AsyncRead + Unpin> TurnTcpRead<T> {
    /// Read the next incoming frame into a `TurnMessageOwned`
    ///
    /// This examines the first 4 bytes to discern between a STUN message
    /// and a TURN ChannelData message. Allocates at most slightly over 64kB.
    ///
    pub(super) async fn read(&mut self) -> Result<TurnMessageOwned, UdpTunnelError> {
        let mut header = [0u8; CHANNEL_DATA_HEADER_SIZE];
        self.0.read_exact(&mut header).await?;

        let channel_num = ChannelNumber(u16::from_be_bytes([header[0], header[1]]));
        let length_field = u16::from_be_bytes([header[2], header[3]]) as usize;
        let mut buffer = Vec::new();

        if channel_num.valid() {
            // This is TURN ChannelData
            let padded_length_field =
                (length_field + CHANNEL_DATA_ALIGN - 1) & !(CHANNEL_DATA_ALIGN - 1);
            buffer.resize(padded_length_field, 0);
            self.0.read_exact(&mut buffer).await?;
            buffer.resize(length_field, 0);
            Ok(TurnMessageOwned::ChannelData(channel_num, buffer))
        } else {
            // This is a STUN Message
            const STUN_HEADER_LEN: usize = 20;
            let total_length = length_field + STUN_HEADER_LEN;
            buffer.resize(total_length, 0);
            buffer[..header.len()].copy_from_slice(&header);
            self.0.read_exact(&mut buffer[header.len()..]).await?;
            let mut message = Message {
                raw: buffer,
                ..Default::default()
            };
            message.decode()?;
            Ok(TurnMessageOwned::Stun(message))
        }
    }
}

/// Issue an arbitrary STUN transaction
///
/// In this module we don't have a need to dispatch arbitrary transaction
/// responses at arbitrary times, we only need to use transactions during
/// initialization.
///
/// This transaction implementation requires a mutable reference for both
/// the TurnTcpRead and TurnTcpWrite for the duration of the transation.
///
/// Waits until a matching reply arrives or an I/O error occurs.
/// Unexpected incoming datagrams are ignored.
///
async fn transaction<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    writer: &mut TurnTcpWrite<W>,
    reader: &mut TurnTcpRead<R>,
    msg: &Message,
) -> Result<Message, UdpTunnelError> {
    log::trace!("stun transaction begin, {:?}", msg);
    writer.write_stun(&msg).await?;
    loop {
        if let TurnMessageOwned::Stun(incoming) = reader.read().await? {
            if incoming.transaction_id == msg.transaction_id {
                log::trace!("stun transaction end, {:?}", incoming);
                return Ok(incoming);
            }
        }
    }
}

/// State for an authenticated STUN/TURN session
pub(super) struct TurnSession {
    pub(super) nonce: Nonce,
    pub(super) realm: Realm,
    pub(super) username: Username,
    pub(super) password: String,
}

impl TurnSession {
    /// Construct a TurnSession from a TurnAuth and a Message
    fn new(auth: &TurnAuth, message: &Message) -> Result<Self, UdpTunnelError> {
        let (username, password) = auth.generate_credentials()?;
        let username = Username::new(ATTR_USERNAME, username);
        let nonce = Nonce::get_from_as(message, ATTR_NONCE)?;
        let realm = Realm::get_from_as(message, ATTR_REALM)?;
        Ok(TurnSession {
            username,
            password,
            realm,
            nonce,
        })
    }

    /// Generate a MessageIntegrity for this session
    fn message_integrity(&self) -> MessageIntegrity {
        MessageIntegrity::new_long_term_integrity(
            self.username.text.clone(),
            self.realm.text.clone(),
            self.password.clone(),
        )
    }
}

impl Setter for TurnSession {
    fn add_to(&self, mut message: &mut Message) -> Result<(), stun::Error> {
        self.username.add_to(&mut message)?;
        self.realm.add_to(&mut message)?;
        self.nonce.add_to(&mut message)?;
        self.message_integrity().add_to(&mut message)?;
        Ok(())
    }
}

/// Results of a successful turn_allocate
pub(super) struct TurnAllocation {
    pub(super) session: TurnSession,
    pub(super) relayed_addr: SocketAddr,
    pub(super) lifetime: Lifetime,
}

/// Issue a TURN "allocate" transaction
///
/// This is the first thing we do on a new TURN-over-TCP connection, and the
/// source of the only full transactions we perform. After allocation has
/// finished, we asynchronously set up any channel bindings that are needed.
///
/// Returns the response message with more information about the allocation.
///
pub(super) async fn turn_allocate<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    mut writer: &mut TurnTcpWrite<W>,
    mut reader: &mut TurnTcpRead<R>,
    auth: &TurnAuth,
) -> Result<TurnAllocation, UdpTunnelError> {
    let proto_udp = RequestedTransport {
        protocol: PROTO_UDP,
    };

    // Unauthenticated request, espected to fail.
    // We need the response to determine the auth nonce and realm.
    let mut message = Message::new();
    message.new_transaction_id()?;
    message.set_type(turn::proto::allocate_request());
    message.write_header();
    proto_udp.add_to(&mut message)?;

    let reply = transaction(&mut writer, &mut reader, &message).await?;
    let session = TurnSession::new(&auth, &reply)?;

    // Authenticated retry
    session.add_to(&mut message)?;
    let reply = transaction(&mut writer, &mut reader, &message).await?;
    log::trace!("received reply to allocate transaction");

    if reply.typ.class != CLASS_SUCCESS_RESPONSE {
        Err(UdpTunnelError::UnsuccessfulStunTransaction)
    } else {
        // Extract relayed address from the reply
        let mut relayed_addr = RelayedAddress::default();
        relayed_addr.get_from(&reply)?;
        let relayed_addr = SocketAddr::new(relayed_addr.ip, relayed_addr.port);

        // Extract the reported lifetime from the reply
        let mut lifetime = Lifetime::default();
        lifetime.get_from(&reply)?;

        Ok(TurnAllocation {
            relayed_addr,
            lifetime,
            session,
        })
    }
}

/// Issue a TURN allocation refresh request
///
/// This does not wait for a reply.
///
pub(super) async fn turn_refresh<W: AsyncWrite + Unpin>(
    writer: &mut TurnTcpWrite<W>,
    session: &TurnSession,
) -> Result<(), UdpTunnelError> {
    let mut message = Message::new();
    message.new_transaction_id()?;
    message.set_type(turn::proto::refresh_request());
    message.write_header();
    session.add_to(&mut message)?;
    writer.write_stun(&message).await?;
    Ok(())
}

/// Issue a TURN binding request
///
/// This does not wait for a reply. We assume the binding is usable immediately,
/// since TURN-over-TCP will not experience reordered or dropped messages.
///
pub(super) async fn turn_bind<W: AsyncWrite + Unpin>(
    writer: &mut TurnTcpWrite<W>,
    session: &TurnSession,
    channel: ChannelNumber,
    peer: SocketAddr,
) -> Result<(), UdpTunnelError> {
    let mut message = Message::new();
    let peer = PeerAddress {
        ip: peer.ip(),
        port: peer.port(),
    };
    message.new_transaction_id()?;
    message.set_type(MessageType::new(METHOD_CHANNEL_BIND, CLASS_REQUEST));
    message.write_header();
    channel.add_to(&mut message)?;
    peer.add_to(&mut message)?;
    session.add_to(&mut message)?;
    writer.write_stun(&message).await?;
    Ok(())
}
