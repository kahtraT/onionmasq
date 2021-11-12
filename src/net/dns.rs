// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use bytes::Bytes;

use dns_message_parser::Dns;

use smoltcp::socket::{SocketHandle, SocketSet};
// use smoltcp::socket::{TcpSocketBuffer, TcpSocket};
use smoltcp::socket::{UdpPacketMetadata, UdpSocket, UdpSocketBuffer};
use smoltcp::wire::IpAddress;

pub struct DnsManager {
    sockets: Vec<SocketHandle>,
}

impl DnsManager {
    pub fn new() -> DnsManager {
        DnsManager {
            sockets: Vec::new(),
        }
    }

    pub fn register_udp_listener(
        &mut self,
        address: IpAddress,
        port: u16,
        sockets: &mut SocketSet,
    ) {
        log::info!(
            "Registering new DNS-over-UDP listener on {}:{}",
            address,
            port
        );

        let rx_buffer = UdpSocketBuffer::new(vec![UdpPacketMetadata::EMPTY], vec![0; 4096]);
        let tx_buffer = UdpSocketBuffer::new(vec![UdpPacketMetadata::EMPTY], vec![0; 4096]);
        let socket = UdpSocket::new(rx_buffer, tx_buffer);

        let handle = sockets.add(socket);
        let mut socket = sockets.get::<UdpSocket>(handle);
        socket.bind((address, port)).unwrap();

        self.sockets.push(handle);
    }

    pub fn process_sockets(&self, sockets: &mut SocketSet) {
        for handle in self.sockets.iter() {
            self.process_socket(*handle, sockets);
        }
    }

    fn process_socket(&self, handle: SocketHandle, sockets: &mut SocketSet) {
        let mut socket = sockets.get::<UdpSocket>(handle);

        match socket.recv() {
            Ok((data, endpoint)) => {
                log::trace!("DNS packet from {}: {:?}", endpoint, data);

                match Dns::decode(Bytes::copy_from_slice(&data[..])) {
                    Ok(question) => {
                        log::trace!("DNS question: {:?}", question);

                        // socket.send_slice(question.as_bytes(), endpoint).unwrap();
                    }
                    Err(error) => {
                        log::error!("Unable to parse DNS request: {}", error);
                    }
                }
            }
            Err(_) => {}
        }
    }
}
