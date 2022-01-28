// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use core::cell::RefCell;
use std::collections::VecDeque;
use std::os::unix::prelude::{AsRawFd, RawFd};

use smoltcp::phy::{Device, DeviceCapabilities, RxToken, TunTapInterface, TxToken};
use smoltcp::time::Instant;
use tokio::io::unix::AsyncFd;

pub struct VirtualTunState {
    incoming_packets: VecDeque<Vec<u8>>,
    poll_mode: VirtualTunPollMode,
}

impl VirtualTunState {
    pub fn new() -> VirtualTunState {
        VirtualTunState {
            incoming_packets: VecDeque::new(),
            poll_mode: VirtualTunPollMode::default(),
        }
    }

    pub fn set_poll_mode(&mut self, poll_mode: VirtualTunPollMode) {
        self.poll_mode = poll_mode;
    }

    pub fn poll_mode(&self) -> VirtualTunPollMode {
        self.poll_mode
    }

    pub fn push_packet(&mut self, packet: Vec<u8>) {
        self.incoming_packets.push_back(packet);
    }

    pub fn pop_packet(&mut self) -> Option<Vec<u8>> {
        self.incoming_packets.pop_front()
    }
}

#[derive(Copy, Clone)]
pub enum VirtualTunPollMode {
    Processing,
    Queuing,
}

impl Default for VirtualTunPollMode {
    fn default() -> Self {
        VirtualTunPollMode::Queuing
    }
}

pub struct VirtualTun {
    device: AsyncFd<TunTapInterface>,
    state: RefCell<VirtualTunState>,
}

impl AsRawFd for VirtualTun {
    fn as_raw_fd(&self) -> RawFd {
        self.device.as_raw_fd()
    }
}

impl<'a> VirtualTun {
    pub fn new(device: TunTapInterface) -> Self {
        VirtualTun {
            device: AsyncFd::new(device).expect("AsyncFd device failed"),
            state: RefCell::new(VirtualTunState::new()),
        }
    }

    pub fn incoming_packets(&self) -> VecDeque<Vec<u8>> {
        self.state.borrow().incoming_packets.clone()
    }

    pub fn set_poll_mode(&self, poll_mode: VirtualTunPollMode) {
        self.state.borrow_mut().set_poll_mode(poll_mode);
    }

    pub fn poll_mode(&self) -> VirtualTunPollMode {
        self.state.borrow().poll_mode()
    }

    pub fn async_device(&self) -> &AsyncFd<TunTapInterface> {
        &self.device
    }

    fn receive_and_queue_packets(&mut self) {
        // Keep track of how many packets we queued.
        let mut packet_counter = 0;

        // We receive packets from our internal device and discard the Tx-token since we can
        // regenerate that from the transmit() method later.
        while let Some((rx_token, _tx_token)) = self.device.get_mut().receive() {
            // We consume the Rx-token to extract the packet content for inspection. The call to
            // unwrap() should be safe here since we return Ok(...) explicitly.
            let rx_packet = rx_token
                .consume(Instant::now(), |packet| Ok(Vec::from(packet)))
                .unwrap();

            // Append the packet to our queue.
            self.state.borrow_mut().push_packet(rx_packet);

            // Increment our packet counter.
            packet_counter += 1;
        }

        // The first loop iteration is always zero.
        if packet_counter > 0 {
            log::trace!("Queued {} packet(s) from the Tun interface", packet_counter);
        }
    }

    fn process_one_queued_packet(
        &'a mut self,
    ) -> Option<(
        <VirtualTun as Device<'a>>::RxToken,
        <VirtualTun as Device<'a>>::TxToken,
    )> {
        self.state.borrow_mut().pop_packet().map(|packet| {
            log::trace!("Processing queued packet from Tun interface");

            // We create a Tx token from our parent device's transmit() method. On TunTapInterface
            // this should never fail and thus the unwrap() call should be safe.
            let device_tx_token = self.device.get_mut().transmit().unwrap();

            // Create our virtual Rx and Tx tokens.
            let rx_token = VirtualRxToken::new(packet);
            let tx_token = VirtualTxToken::new(device_tx_token);

            // Return values.
            (rx_token, tx_token)
        })
    }
}

pub struct VirtualRxToken {
    packet: Vec<u8>,
}

impl VirtualRxToken {
    pub fn new(packet: Vec<u8>) -> Self {
        VirtualRxToken { packet }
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

pub struct VirtualTxToken<Tx: TxToken> {
    token: Tx,
}

impl<Tx: TxToken> VirtualTxToken<Tx> {
    pub fn new(token: Tx) -> VirtualTxToken<Tx> {
        VirtualTxToken { token }
    }
}

impl<Tx: TxToken> TxToken for VirtualTxToken<Tx> {
    fn consume<R, F: FnOnce(&mut [u8]) -> smoltcp::Result<R>>(
        self,
        timestamp: Instant,
        length: usize,
        f: F,
    ) -> smoltcp::Result<R> {
        self.token.consume(timestamp, length, f)
    }
}

impl<'a> Device<'a> for VirtualTun {
    type RxToken = VirtualRxToken;
    type TxToken = VirtualTxToken<<TunTapInterface as Device<'a>>::TxToken>;

    fn capabilities(&self) -> DeviceCapabilities {
        self.device.get_ref().capabilities()
    }

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        match self.poll_mode() {
            VirtualTunPollMode::Queuing => {
                self.receive_and_queue_packets();
                None
            }
            VirtualTunPollMode::Processing => self.process_one_queued_packet(),
        }
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        self.device.get_mut()
            .transmit()
            .map(|token| VirtualTxToken::new(token))
    }
}
