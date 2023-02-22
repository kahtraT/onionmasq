//! Utilities for inspecting packets before they're passed to `smoltcp`.

use smoltcp::phy::{Device, DeviceCapabilities, RxToken as SmolRxToken};
use smoltcp::time::Instant;
use std::collections::VecDeque;

pub type Packet = Vec<u8>;

/// A `smoltcp::phy::Device` that allows inspecting received packets before they're processed
/// by the rest of the `smoltcp` stack.
///
/// # Usage
///
/// By default, this device won't ever propagate packets up to the rest of the `smoltcp` stack;
/// instead, it reads packets from its wrapped device and enqueues them.
///
/// In order to get it to propagate packets, you must call `inspect_packets` to inspect a set
/// of queued packets, take any actions you'd like based on the contents of the packets, and then
/// call `done_inspecting` to mark the inspected packets as ready for forwarding. You must then
/// call the smoltcp `Interface::poll` function in order to make progress.
pub struct VirtualDevice<D> {
    device: D,
    unprocessed: VecDeque<Packet>,
    processed: VecDeque<Packet>,
    processed_usable: bool,
}

impl<'a, D> VirtualDevice<D>
where
    D: for<'d> Device<'d>,
{
    /// Wrap an existing `smoltcp::phy::Device`.
    pub fn new(device: D) -> Self {
        Self {
            device,
            unprocessed: VecDeque::new(),
            processed: VecDeque::new(),
            processed_usable: false,
        }
    }

    /// Inspect all unprocessed packets that have been queued up by the `VirtualDevice` since the
    /// last time this was called.
    ///
    /// `inspector` will be called with each packet, and can take actions based on the packets.
    ///
    /// You MUST call `done_inspecting` (and then poll the smoltcp interface) in order to make
    /// progress when you're done acting on the packet contents.
    pub fn inspect_packets<F>(&mut self, mut inspector: F)
    where
        F: FnMut(&Packet),
    {
        self.processed_usable = false;
        for pkt in self.unprocessed.drain(..) {
            inspector(&pkt);
            self.processed.push_back(pkt);
        }
    }

    /// Allow the `VirtualDevice` to forward packets that were inspected with `inspect_packets`.
    pub fn done_inspecting(&mut self) {
        self.processed_usable = true;
    }

    /// Move packets into the unprocessed queue.
    #[allow(clippy::type_complexity)]
    fn queue(
        &'a mut self,
    ) -> Option<(
        <VirtualDevice<D> as Device<'a>>::RxToken,
        <VirtualDevice<D> as Device<'a>>::TxToken,
    )> {
        // We receive packets from our internal device and discard the Tx-token since we can
        // regenerate that from the transmit() method later.
        while let Some((rx_token, _tx_token)) = self.device.receive() {
            // We consume the Rx-token to extract the packet content for inspection. The call to
            // unwrap() should be safe here since we return Ok(...) explicitly.
            #[allow(clippy::unwrap_used)]
            let packet = rx_token
                .consume(Instant::now(), |packet| Ok(Packet::from(packet)))
                .unwrap();

            // Append the packet to our queue.
            self.unprocessed.push_back(packet);
        }
        None
    }

    /// Yield packets from our processed queue.
    #[allow(clippy::type_complexity)]
    fn forward(
        &'a mut self,
    ) -> Option<(
        <VirtualDevice<D> as Device<'a>>::RxToken,
        <VirtualDevice<D> as Device<'a>>::TxToken,
    )> {
        if let Some(device_tx_token) = self.device.transmit() {
            self.processed.pop_front().map(|packet| {
                let rx_token = RxToken { packet };
                let tx_token = TxToken {
                    lower: device_tx_token,
                };
                (rx_token, tx_token)
            })
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct RxToken {
    packet: Packet,
}

impl smoltcp::phy::RxToken for RxToken {
    fn consume<R, F>(mut self, _timestamp: Instant, f: F) -> smoltcp::Result<R>
    where
        F: FnOnce(&mut [u8]) -> smoltcp::Result<R>,
    {
        f(&mut self.packet)
    }
}

pub struct TxToken<Tx: smoltcp::phy::TxToken> {
    lower: Tx,
}

impl<Tx: smoltcp::phy::TxToken> smoltcp::phy::TxToken for TxToken<Tx> {
    fn consume<R, F>(self, timestamp: Instant, len: usize, f: F) -> smoltcp::Result<R>
    where
        F: FnOnce(&mut [u8]) -> smoltcp::Result<R>,
    {
        self.lower.consume(timestamp, len, f)
    }
}

impl<'a, D> Device<'a> for VirtualDevice<D>
where
    D: for<'d> Device<'d>,
{
    type RxToken = RxToken;
    type TxToken = TxToken<<D as Device<'a>>::TxToken>;

    fn receive(&'a mut self) -> Option<(Self::RxToken, Self::TxToken)> {
        if !self.processed.is_empty() && self.processed_usable {
            self.forward()
        } else {
            self.queue()
        }
    }

    fn transmit(&'a mut self) -> Option<Self::TxToken> {
        self.device.transmit().map(|lower| TxToken { lower })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        self.device.capabilities()
    }
}
