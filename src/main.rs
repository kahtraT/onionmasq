use core::cell::RefCell;

use std::os::unix::io::AsRawFd;
use std::net::{SocketAddr, IpAddr};

use simple_logger::SimpleLogger;

extern crate clap;
use clap::{App, Arg};

extern crate log;
use log::debug;

extern crate smoltcp;
use smoltcp::iface::{InterfaceBuilder};
use smoltcp::phy::{wait as phy_wait, Medium, TunTapInterface};
use smoltcp::socket::{SocketSet, TcpSocketBuffer, TcpSocket};
use smoltcp::time::Instant;
use smoltcp::wire::{Ipv4Packet, TcpPacket, IpProtocol};

mod net;
use net::*;

fn main() {
    // Setup our logger.
    SimpleLogger::new().env().init().unwrap();

    // We use Clap for handling arguments to our process.
    let matches = App::new("Onionmasq")
        .bin_name("onionmasq")
        .about(env!("CARGO_PKG_DESCRIPTION"))
        .version(env!("CARGO_PKG_VERSION"))
        .author(env!("CARGO_PKG_AUTHORS"))
        .arg(
            Arg::with_name("interface")
                .required(true)
                .takes_value(true)
                .index(1)
                .default_value("onion0")
                .help("Specify the interface to listen on"),
        )
        .get_matches();

    // Which interface do we use?
    let interface_name = matches.value_of("interface").unwrap();

    // Create our device.
    let device = TunTapInterface::new(&interface_name, Medium::Ip).unwrap();
    let device_fd = device.as_raw_fd();

    // Create our virtual device.
    let device = VirtualDevice::new(device);

    // Create our interface.
    let interface_builder = InterfaceBuilder::new(device).ip_addrs([]).any_ip(true);

    // Finalize our interface.
    let mut interface = interface_builder.finalize();

    // Our sockets.
    let mut sockets = SocketSet::new(vec![]);

    log::info!("Starting main loop");

    loop {
        let timestamp = Instant::now();

        // The first poll stores the packets in the device buffers.
        log::info!("First poll");

        match interface.poll(&mut sockets, timestamp) {
            Ok(_) => {}
            Err(error) => {
                debug!("Poll error: {}", error)
            }
        }

        // Handle incoming packet.
        if let Some(packet) = interface.device().incoming_packet() {
            match Ipv4Packet::new_checked(&packet[..]) {
                Ok(packet) => {
                    log::info!("Bueno: {:?}", packet);

                    match packet.protocol() {
                        IpProtocol::Tcp => {
                            match TcpPacket::new_checked(packet.payload()) {
                                Ok(tcp_packet) => {
                                    if tcp_packet.syn() && ! tcp_packet.ack() {
                                        let src_addr = packet.src_addr();
                                        let src_port = tcp_packet.src_port();
                                        let dst_addr = packet.dst_addr();
                                        let dst_port = tcp_packet.dst_port();

                                        log::info!("Incoming connection: {}:{} -> {}:{}",
                                                   src_addr,
                                                   src_port,
                                                   dst_addr,
                                                   dst_port
                                                   );

                                        let mut socket = TcpSocket::new(
                                            TcpSocketBuffer::new(vec![0; 4096]),
                                            TcpSocketBuffer::new(vec![0; 4096]));

                                        socket.listen((dst_addr, dst_port)).unwrap();
                                        let _handle = sockets.add(socket);
                                    }
                                },

                                Err(err) => {
                                    log::error!("Unable to create TCP packet: {}", err);
                                },
                            }
                        },

                        _ => {
                            log::error!("Ignoring ...");
                        }
                    }
                },

                Err(err) => {
                    log::error!("Error: {}", err);
                },
            }
        }

        // The second poll actually moves things forward.
        log::info!("Second poll");

        match interface.poll(&mut sockets, timestamp) {
            Ok(_) => {}
            Err(error) => {
                debug!("Poll error: {}", error)
            }
        }

        log::info!("Wait");
        phy_wait(device_fd, interface.poll_delay(&sockets, timestamp)).expect("wait error");
    }
}
