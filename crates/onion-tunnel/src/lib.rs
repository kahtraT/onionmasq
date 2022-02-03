mod device;
mod parser;

use device::VirtualDevice;
use log::{debug, info};
use smoltcp::{
    iface::{Interface, InterfaceBuilder, Routes},
    phy::{Medium, TunTapInterface},
    wire::{IpAddress, IpCidr, Ipv4Address},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use crate::parser::Parser;

pub struct OnionTunnel<'a> {
    iface_name: String,
    iface: Arc<Mutex<Interface<'a, VirtualDevice<TunTapInterface>>>>,
}

impl<'a> OnionTunnel<'a> {
    pub fn new(iface_name: &str) -> Self {
        let tun = TunTapInterface::new(iface_name, Medium::Ip).expect("Unable to create TUN iface");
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
            iface: Arc::new(Mutex::new(iface_builder.finalize())),
        }
    }

    fn iface_poll(&self, timestamp: smoltcp::time::Instant) {
        match self.iface.lock().unwrap().poll(timestamp) {
            Ok(_) | Err(smoltcp::Error::Exhausted) => {}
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
            self.iface_poll(timestamp);

            let mut packets = self.iface.lock().unwrap().device_mut().take_recv_queue();

            // Handle incoming packet. Drain packets as we process them.
            while let Some(packet) = packets.pop_front() {
                if let Some(tcp_socket) = Parser::parse(packet).take() {
                    let _handle = self.iface.lock().unwrap().add_socket(tcp_socket);
                }
            }

            // The second poll we do process packets in the receive queue from the first poll.
            self.iface_poll(timestamp);
        }
    }
}
