// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use log::info;

pub struct DevicePacketObserver {
}

impl DevicePacketObserver {
    pub fn new() -> DevicePacketObserver {
        DevicePacketObserver { }
    }

    pub fn incoming_packet(&self, packet: &[u8]) -> bool {
        info!("Received packet: {:?}", packet);
        // Let's not drop this packet.
        false
    }

    pub fn outgoing_packet(&self, packet: &[u8]) -> bool {
        info!("Sending packet: {:?}", packet);
        // Let's not drop this packet.
        false
    }
}
