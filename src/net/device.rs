// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use core::cell::RefCell;

use smoltcp::phy::{Device, DeviceCapabilities, RxToken, TxToken};
use smoltcp::time::Instant;

pub struct VirtualDeviceState
{
    incoming_packet: Option<Vec<u8>>,
}

impl VirtualDeviceState {
    pub fn new() -> VirtualDeviceState {
        VirtualDeviceState {
            incoming_packet: None,
        }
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
            device,
            state: RefCell::new(VirtualDeviceState::new()),
        }
    }

    pub fn incoming_packet(&self) -> Option<Vec<u8>> {
        self.state.borrow().incoming_packet.clone()
    }
}

pub struct VirtualRxToken<'a> {
    state: &'a RefCell<VirtualDeviceState>,
    packet: Vec<u8>,
}

impl<'a> VirtualRxToken<'a> {
    pub fn new(state: &'a RefCell<VirtualDeviceState>, packet: Vec<u8>) -> VirtualRxToken<'a> {
        VirtualRxToken {
            state,
            packet,
        }
    }
}

impl<'a> RxToken for VirtualRxToken<'a> {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        mut self,
        timestamp: Instant,
        f: F,
    ) -> smoltcp::Result<R> {
        f(&mut self.packet[..])
    }
}

pub struct VirtualTxToken<'a, Tx: TxToken> {
    state: &'a RefCell<VirtualDeviceState>,
    token: Tx,
}

impl<'a, Tx: TxToken> VirtualTxToken<'a, Tx> {
    pub fn new(state: &'a RefCell<VirtualDeviceState>, token: Tx) -> VirtualTxToken<'a, Tx> {
        VirtualTxToken {
            state,
            token,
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
        self.token.consume(timestamp, length, f)
    }
}

impl<'a, D> Device<'a> for VirtualDevice<D>
where
    D: for<'b> Device<'b>,
{
    type RxToken = VirtualRxToken<'a>;
    type TxToken = VirtualTxToken<'a, <D as Device<'a>>::TxToken>;

    fn capabilities(&self) -> DeviceCapabilities {
        self.device.capabilities()
    }

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        if self.state.borrow().incoming_packet.is_none() {
            if let Some((rx_token, _)) = self.device.receive() {
                log::info!("self.device.receive() returned data");

                let rx_packet = rx_token.consume(Instant::now(), |packet| {
                    Ok(Vec::from(packet))
                }).unwrap();
                self.state.borrow_mut().incoming_packet = Some(rx_packet);
                return None;
            }
        } else {
            assert!(self.state.borrow().incoming_packet.is_some());
            let data = self.state.borrow().incoming_packet.as_ref().unwrap().clone();
            let rx_token = VirtualRxToken::new(&self.state, data);
            let tx_token = VirtualTxToken::new(&self.state, self.device.transmit().unwrap());
            self.state.borrow_mut().incoming_packet = None;
            return Some((rx_token, tx_token));
        }

        return None;
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        self.device.transmit().map(|token| VirtualTxToken::new(&self.state, token))
    }
}
