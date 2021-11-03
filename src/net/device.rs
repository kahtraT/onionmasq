// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use std::collections::VecDeque;

use core::cell::RefCell;

use smoltcp::phy::{Device, DeviceCapabilities, RxToken, TxToken};
use smoltcp::time::Instant;
use smoltcp::{Error};

use crate::observer::{DevicePacketObserver};

trait VirtualDevicePacketObserver {
    fn notify_incoming_packet(&self, packet: &[u8]) -> bool;
    fn notify_outgoing_packet(&self, packet: &[u8]) -> bool;
}

#[derive(Copy, Clone, Debug)]
pub enum VirtualDeviceAction {
    StorePackets,
    ReturnPackets,
}

pub struct VirtualDeviceState {
    ingress_packets: VecDeque<Vec<u8>>,
    egress_packets: VecDeque<Vec<u8>>,
    action: VirtualDeviceAction,
    observer: RefCell<DevicePacketObserver>,
}

impl VirtualDeviceState {
    pub fn new(observer: RefCell<DevicePacketObserver>) -> VirtualDeviceState {
        VirtualDeviceState {
            ingress_packets: VecDeque::new(),
            egress_packets: VecDeque::new(),
            action: VirtualDeviceAction::StorePackets,
            observer: observer,
        }
    }

    pub fn ingress_packet_read(&mut self) -> Option<Vec<u8>> {
        log::debug!("Read ingress packet");
        self.ingress_packets.pop_front()
    }

    pub fn ingress_packet_write(&mut self, packet: &[u8]) {
        log::debug!("Wrote ingress packet");
        self.ingress_packets.push_back(Vec::from(packet))
    }

    pub fn ingress_packet_count(&self) -> usize {
        self.ingress_packets.len()
    }

    pub fn egress_packet_read(&mut self) -> Option<Vec<u8>> {
        log::debug!("Read egress packet");
        self.egress_packets.pop_front()
    }

    pub fn egress_packet_write(&mut self, packet: &[u8]) {
        log::debug!("Wrote egress packet");
        self.egress_packets.push_back(Vec::from(packet))
    }

    pub fn egress_packet_count(&self) -> usize {
        self.egress_packets.len()
    }

    pub fn next_action(&mut self) -> VirtualDeviceAction {
        let current_action = self.action;
        log::info!("Current state: {:?}", current_action);

        self.action = match current_action {
            VirtualDeviceAction::StorePackets => VirtualDeviceAction::ReturnPackets,
            VirtualDeviceAction::ReturnPackets => VirtualDeviceAction::StorePackets,
        };

        current_action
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
    pub fn new(device: D, observer: RefCell<DevicePacketObserver>) -> VirtualDevice<D> {
        VirtualDevice {
            device: device,
            state: RefCell::new(VirtualDeviceState::new(observer)),
        }
    }
}

pub struct VirtualRxToken<'a, Rx: RxToken> {
    state: &'a RefCell<VirtualDeviceState>,
    token: Rx,
}

impl<'a, Rx: RxToken> VirtualRxToken<'a, Rx> {
    pub fn new(state: &'a RefCell<VirtualDeviceState>, token: Rx) -> VirtualRxToken<'a, Rx> {
        VirtualRxToken {
            state: state,
            token: token,
        }
    }
}

impl<'a, Rx: RxToken> RxToken for VirtualRxToken<'a, Rx> {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        self,
        timestamp: Instant,
        f: F,
    ) -> smoltcp::Result<R> {
        let action = self.state.borrow_mut().next_action();

        match action {
            VirtualDeviceAction::StorePackets => {
                assert_eq!(self.state.borrow().ingress_packet_count(), 0);

                let packet = self.token.consume(timestamp, |packet| {
                    Ok(Vec::from(packet))
                }).unwrap();

                self.state.borrow_mut().ingress_packet_write(&packet[..]);

                // FIXME(ahf): We could use a better error code here?
                Err(Error::NotSupported)
            },

            VirtualDeviceAction::ReturnPackets => {
                assert_eq!(self.state.borrow().ingress_packet_count(), 1);

                let mut packet = self.state.borrow_mut().ingress_packet_read().expect("missing ingress packet");

                if self.state.borrow().observer.borrow().incoming_packet(&packet) {
                    Err(Error::Dropped)
                } else {
                    f(&mut packet[..])
                }
            },
        }
    }
}

pub struct VirtualTxToken<'a, Tx: TxToken> {
    state: &'a RefCell<VirtualDeviceState>,
    token: Tx,
}

impl<'a, Tx: TxToken> VirtualTxToken<'a, Tx> {
    pub fn new(state: &'a RefCell<VirtualDeviceState>, token: Tx) -> VirtualTxToken<'a, Tx> {
        VirtualTxToken {
            state: state,
            token: token,
        }
    }
}

impl<'a, Tx: TxToken> TxToken for VirtualTxToken<'a, Tx> {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        self,
        timestamp: Instant,
        length: usize,
        f: F,
    ) -> smoltcp::Result<R> {
        let action = self.state.borrow_mut().next_action();

        match action {
            VirtualDeviceAction::StorePackets => {
                assert_eq!(self.state.borrow().egress_packet_count(), 0);

                let packet = self.token.consume(timestamp, length, |packet| {
                    Ok(Vec::from(packet))
                }).unwrap();

                self.state.borrow_mut().egress_packet_write(&packet[..]);

                // FIXME(ahf): We could use a better error code here?
                Err(Error::NotSupported)
            },

            VirtualDeviceAction::ReturnPackets => {
                assert_eq!(self.state.borrow().egress_packet_count(), 1);

                let mut packet = self.state.borrow_mut().egress_packet_read().expect("missing egress packet");

                if self.state.borrow().observer.borrow().outgoing_packet(&packet) {
                    Err(Error::Dropped)
                } else {
                    f(&mut packet[..])
                }
            },
        }
    }
}

impl<'a, D> Device<'a> for VirtualDevice<D>
where
    D: for<'b> Device<'b>,
{
    type RxToken = VirtualRxToken<'a, <D as Device<'a>>::RxToken>;
    type TxToken = VirtualTxToken<'a, <D as Device<'a>>::TxToken>;

    fn capabilities(&self) -> DeviceCapabilities {
        self.device.capabilities()
    }

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        if let Some((rx_token, tx_token)) = self.device.receive() {
            let rx_token = VirtualRxToken::new(&self.state, rx_token);
            let tx_token = VirtualTxToken::new(&self.state, tx_token);

            log::info!("Returning token");
            return Some((rx_token, tx_token));
        }

        log::info!("Returning nothing");
        return None;
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        self.device.transmit().map(|token| VirtualTxToken::new(&self.state, token))
    }
}
