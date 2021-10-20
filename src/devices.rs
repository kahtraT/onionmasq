// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use core::cell::RefCell;

use smoltcp::phy::{Device, DeviceCapabilities, RxToken, TxToken};
use smoltcp::time::Instant;

struct VirtualDeviceState {
    ingress_packets: Vec<Vec<u8>>,
    egress_packets: Vec<Vec<u8>>,
}

impl VirtualDeviceState {
    pub fn new() -> VirtualDeviceState {
        VirtualDeviceState {
            ingress_packets: Vec::new(),
            egress_packets: Vec::new(),
        }
    }

    pub fn write_packet(&mut self, packet: &[u8]) {
        self.ingress_packets.push(Vec::from(packet))
    }

    pub fn read_packet(&mut self) -> Option<Vec<u8>> {
        self.egress_packets.pop()
    }
}

pub struct VirtualDevice<D>
where
    D: for<'a> Device<'a>,
{
    device: D,
    state: RefCell<VirtualDeviceState>,
}

impl<D: for<'a> Device<'a>> VirtualDevice<D> {
    pub fn new(device: D) -> VirtualDevice<D> {
        VirtualDevice {
            device: device,
            state: RefCell::new(VirtualDeviceState::new()),
        }
    }

    pub fn write_packet(&mut self, packet: &[u8]) {
        self.state.borrow_mut().write_packet(packet)
    }

    pub fn read_packet(&mut self) -> Option<Vec<u8>> {
        self.state.borrow_mut().read_packet()
    }
}

pub struct VirtualRxToken {
    packet: Vec<u8>,
}

impl VirtualRxToken {
    pub fn new(packet: &[u8]) -> VirtualRxToken {
        VirtualRxToken {
            packet: Vec::from(packet),
        }
    }

    pub fn packet(&self) -> &Vec<u8> {
        &self.packet
    }
}

impl RxToken for VirtualRxToken {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        mut self,
        _timestamp: Instant,
        f: F,
    ) -> smoltcp::Result<R> {
        f(&mut self.packet[..])
    }
}

pub struct VirtualTxToken<'a> {
    state: &'a RefCell<VirtualDeviceState>,
}

impl<'a> VirtualTxToken<'a> {
    fn new(state: &'a RefCell<VirtualDeviceState>) -> VirtualTxToken {
        VirtualTxToken { state }
    }
}

impl<'a> TxToken for VirtualTxToken<'a> {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        self,
        _timestamp: Instant,
        length: usize,
        f: F,
    ) -> smoltcp::Result<R> {
        let mut packet = vec![0; length];
        let result = f(&mut packet);
        self.state.borrow_mut().write_packet(&packet[..]);
        result
    }
}

impl<'a, D> Device<'a> for VirtualDevice<D>
where
    D: for<'b> Device<'b>,
{
    type RxToken = VirtualRxToken;
    type TxToken = VirtualTxToken<'a>;

    fn capabilities(&self) -> DeviceCapabilities {
        self.device.capabilities()
    }

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        if let Some(packet) = self.state.borrow_mut().read_packet() {
            let rx = VirtualRxToken::new(&packet);
            let tx = VirtualTxToken::new(&self.state);

            Some((rx, tx))
        } else {
            None
        }
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        Some(VirtualTxToken::new(&self.state))
    }
}
