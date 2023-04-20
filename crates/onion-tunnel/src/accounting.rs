//! Support for tracking bandwidth usage.

use std::sync::atomic::{AtomicU64, Ordering};

/// The singleton instance of `BandwidthCounter`.
static BANDWIDTH_COUNTER: BandwidthCounter = BandwidthCounter::new();

/// A singleton `struct` that tracks bytes sent and received by Arti over the network.
pub struct BandwidthCounter {
    bytes_rx: AtomicU64,
    bytes_tx: AtomicU64,
}

impl BandwidthCounter {
    const fn new() -> Self {
        Self {
            bytes_rx: AtomicU64::new(0),
            bytes_tx: AtomicU64::new(0),
        }
    }

    /// Reset the counter to zero.
    pub fn reset() {
        BANDWIDTH_COUNTER.bytes_rx.store(0, Ordering::SeqCst);
        BANDWIDTH_COUNTER.bytes_tx.store(0, Ordering::SeqCst);
    }

    /// Get the current count of received bytes since last reset.
    pub fn bytes_rx() -> u64 {
        BANDWIDTH_COUNTER.bytes_rx.load(Ordering::Relaxed)
    }

    /// Get the current count of sent bytes since last reset.
    pub fn bytes_tx() -> u64 {
        BANDWIDTH_COUNTER.bytes_tx.load(Ordering::Relaxed)
    }

    /// Increment the number of received bytes.
    pub(crate) fn on_rx(bytes: u64) {
        BANDWIDTH_COUNTER
            .bytes_rx
            .fetch_add(bytes, Ordering::Relaxed);
    }

    /// Increment the number of sent bytes.
    pub(crate) fn on_tx(bytes: u64) {
        BANDWIDTH_COUNTER
            .bytes_tx
            .fetch_add(bytes, Ordering::Relaxed);
    }
}
