mod device;

use log::{debug, info};
use smoltcp::{
    iface::{Interface, InterfaceBuilder, Routes},
    phy::{Medium, TunTapInterface},
    socket::{TcpSocket, TcpSocketBuffer},
    wire::{IpAddress, IpCidr, IpProtocol, Ipv4Address, Ipv4Packet, TcpPacket},
};
use std::os::unix::{io::AsRawFd, prelude::RawFd};
use std::{cell::RefCell, collections::BTreeMap};
use tokio::io::unix::AsyncFd;

use device::VirtualDevice;

use crate::device::VirtualDevicePollMode;

struct AsyncTun<'a> {
    inner: AsyncFd<&'a OnionTunnel<'a>>,
}

pub struct OnionTunnel<'a> {
    iface_name: String,
    iface_fd: i32,
    iface: RefCell<Interface<'a, VirtualDevice<TunTapInterface>>>,
}

impl<'a> AsRawFd for &OnionTunnel<'a> {
    fn as_raw_fd(&self) -> RawFd {
        self.iface_fd
    }
}

impl<'a> OnionTunnel<'a> {
    pub fn new(iface_name: &str) -> Self {
        let tun = TunTapInterface::new(iface_name, Medium::Ip).expect("Unable to create TUN iface");
        let iface_fd = tun.as_raw_fd();
        let device = VirtualDevice::new(tun);

        // Create our iface.
        let mut routes = Routes::new(BTreeMap::new());
        routes
            .add_default_ipv4_route(Ipv4Address::new(0, 0, 0, 1))
            .expect("Unable to add default IPv4 route");
        let iface_builder = InterfaceBuilder::new(device, Vec::new())
            .ip_addrs([IpCidr::new(IpAddress::v4(0, 0, 0, 1), 0)])
            .routes(routes)
            .any_ip(true);

        Self {
            iface_name: iface_name.to_string(),
            iface_fd,
            iface: RefCell::new(iface_builder.finalize()),
        }
    }

    fn parse_tcp_packet(&self, packet: &TcpPacket<&[u8]>) -> Option<TcpSocket> {
        if packet.syn() && !packet.ack() {
            Some(TcpSocket::new(
                TcpSocketBuffer::new(vec![0; 4096]),
                TcpSocketBuffer::new(vec![0; 4096]),
            ))
        } else {
            None
        }
    }

    fn parse_ipv4_packet(&self, packet: &Ipv4Packet<&[u8]>) -> Option<TcpSocket> {
        match packet.protocol() {
            IpProtocol::Tcp => match TcpPacket::new_checked(packet.payload()) {
                Ok(tcp_packet) => {
                    let mut tcp_socket = self.parse_tcp_packet(&tcp_packet);
                    if let Some(ref mut socket) = tcp_socket {
                        let src_addr = packet.src_addr();
                        let src_port = tcp_packet.src_port();
                        let dst_addr = packet.dst_addr();
                        let dst_port = tcp_packet.dst_port();

                        log::info!(
                            "New incoming TCP connection: {}:{} -> {}:{}",
                            src_addr,
                            src_port,
                            dst_addr,
                            dst_port
                        );

                        socket.listen((dst_addr, dst_port)).unwrap();
                    }
                    return tcp_socket;
                }
                Err(err) => {
                    log::error!("Unable to create TCP packet: {}", err);
                }
            },
            _ => {} // Ignore non TCP streams.
        }
        None
    }

    fn handle_packet(&self, packet: &Vec<u8>) -> Option<TcpSocket> {
        match Ipv4Packet::new_checked(&packet[..]) {
            Ok(packet) => self.parse_ipv4_packet(&packet),
            Err(err) => {
                log::error!("Error: {}", err);
                None
            }
        }
    }

    fn iface_poll(&self, timestamp: smoltcp::time::Instant, mode: VirtualDevicePollMode) {
        self.iface.borrow().device().set_poll_mode(mode);
        match self.iface.borrow_mut().poll(timestamp) {
            Ok(_) => {}
            Err(error) => {
                debug!("Poll error: {}", error)
            }
        }
    }

    pub async fn start(&'a self) {
        info!("Starting onion tunnel on TUN iface {}", self.iface_name);

        loop {
            let timestamp = smoltcp::time::Instant::now();

            // The first poll we queue packets in the receive queue.
            self.iface_poll(timestamp, VirtualDevicePollMode::QueuePackets);

            // Handle incoming packet.
            for packet in self.iface.borrow().device().incoming_packets().iter() {
                if let Some(tcp_socket) = self.handle_packet(&packet) {
                    self.iface.borrow_mut().add_socket(tcp_socket);
                }
            }

            // The second poll we do process packets in the receive queue from the first poll.
            self.iface_poll(timestamp, VirtualDevicePollMode::ProcessQueuedPackets);

            // XXX: This is very hackish but also unclear if that is the right way to work.
            //
            // Essentially, we build the AsyncTun() object with ourself and then set a tokio
            // timeout on the future before restarting the loop.
            let async_tun = AsyncTun {
                inner: AsyncFd::new(self).unwrap(),
            };
            let read_fut = async_tun.inner.readable();

            let timeout = if let Some(delay) = self.iface.borrow().poll_delay(timestamp) {
                delay
            } else {
                smoltcp::time::Duration::from_secs(0)
            };

            let _ = tokio::time::timeout(timeout.into(), read_fut).await;
        }
    }
}
