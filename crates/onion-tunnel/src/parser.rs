use smoltcp::wire::IpEndpoint;
use smoltcp::{
    socket::{TcpSocket, TcpSocketBuffer},
    wire::{IpProtocol, Ipv4Packet, TcpPacket},
};
use tracing::{debug, trace, warn};

use crate::device::Packet;

pub struct ParseResult {
    pub source: IpEndpoint,
    pub dest: IpEndpoint,
    pub socket: TcpSocket<'static>,
}

pub struct Parser {}

impl Parser {
    fn parse_tcp_packet(packet: &TcpPacket<&[u8]>) -> Option<TcpSocket<'static>> {
        if packet.syn() && !packet.ack() {
            Some(TcpSocket::new(
                TcpSocketBuffer::new(vec![0; 4096]),
                TcpSocketBuffer::new(vec![0; 4096]),
            ))
        } else {
            None
        }
    }

    fn parse_ipv4_packet(packet: &Ipv4Packet<&[u8]>) -> Option<ParseResult> {
        if packet.protocol() == IpProtocol::Tcp {
            match TcpPacket::new_checked(packet.payload()) {
                Ok(tcp_packet) => {
                    #[cfg(feature = "very-verbose")]
                    trace!(
                        "pkt {}:{} -> {}:{}{}{}{}{}{}{}",
                        packet.src_addr(),
                        tcp_packet.src_port(),
                        packet.dst_addr(),
                        tcp_packet.dst_port(),
                        if tcp_packet.syn() { " syn" } else { "" },
                        if tcp_packet.ack() { " ack" } else { "" },
                        if tcp_packet.fin() { " fin" } else { "" },
                        if tcp_packet.rst() { " rst" } else { "" },
                        if tcp_packet.psh() { " psh" } else { "" },
                        if tcp_packet.urg() { " urg" } else { "" },
                    );
                    if let Some(mut socket) = Parser::parse_tcp_packet(&tcp_packet) {
                        let src_addr = packet.src_addr();
                        let src_port = tcp_packet.src_port();
                        let dst_addr = packet.dst_addr();
                        let dst_port = tcp_packet.dst_port();

                        trace!(
                            "New incoming TCP connection: {}:{} -> {}:{}",
                            src_addr,
                            src_port,
                            dst_addr,
                            dst_port
                        );

                        assert!(!socket.is_open());
                        assert!(!socket.is_active());

                        if let Err(e) = socket.listen((dst_addr, dst_port)) {
                            // This is either because it's unaddressable or already open. Either way,
                            // it's not a serious problem.
                            warn!("Failed to create listening socket: {}", e);
                        }
                        return Some(ParseResult {
                            source: IpEndpoint {
                                addr: src_addr.into(),
                                port: src_port,
                            },
                            dest: IpEndpoint {
                                addr: dst_addr.into(),
                                port: dst_port,
                            },
                            socket,
                        });
                    }
                }
                Err(err) => {
                    warn!("Unable to create TCP packet: {}", err);
                }
            }
        }
        None
    }

    pub fn parse(packet: &Packet) -> Option<ParseResult> {
        // FIXME(eta): Surely we should check the protocol on the packet first...?
        match Ipv4Packet::new_checked(packet.as_slice()) {
            Ok(v) => Parser::parse_ipv4_packet(&v),
            Err(e) => {
                debug!("Failed to parse packet as IPv4: {}", e);
                None
            }
        }
    }
}
