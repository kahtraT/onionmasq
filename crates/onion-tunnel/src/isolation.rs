//! Utilities for circuit isolation.

use arti_client::isolation::IsolationHelper;

/// A reimplementation of the arti `IsolationToken`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OnionIsolationKey(pub u64);

impl IsolationHelper for OnionIsolationKey {
    fn compatible_same_type(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn join_same_type(&self, other: &Self) -> Option<Self> {
        if other == self {
            Some(*self)
        } else {
            None
        }
    }
}
