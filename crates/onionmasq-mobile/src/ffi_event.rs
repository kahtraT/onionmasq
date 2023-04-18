use arti_client::status::BootstrapStatus;
use serde::{Deserialize, Serialize};

// Bootstrap event for sending over FFI as json String
// Derived from client-arti's BootstrapStatus
#[derive(Serialize, Deserialize, Debug)]
pub struct BootstrapEvent {
    bootstrap_percent: i32,
    is_ready_for_traffic: bool,
    bootstrap_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    blockage_message: Option<String>,
}

impl BootstrapEvent {
    pub fn new_done() -> Self {
        Self {
            bootstrap_percent: 100,
            is_ready_for_traffic: true,
            bootstrap_status: "Bootstrapping complete".into(),
            blockage_message: None,
        }
    }
    pub fn new(bootstrap_status: BootstrapStatus) -> Self {
        let percent = (bootstrap_status.as_frac() * 100.0).round() as i32;
        // NOTE(eta): We should also get the blockage kind out, when arti exports it properly.
        let blockage = bootstrap_status
            .blocked()
            .map(|blockage| blockage.to_string());
        Self {
            bootstrap_percent: percent,
            is_ready_for_traffic: bootstrap_status.ready_for_traffic(),
            bootstrap_status: bootstrap_status.to_string(),
            blockage_message: blockage,
        }
    }
}
