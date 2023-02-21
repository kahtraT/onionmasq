use arti_client::status::{Blockage, BootstrapStatus};
use serde::{Deserialize, Serialize};

// Bootstrap event for sending over FFI as json String
// Derived from client-arti's BootstrapStatus
#[derive(Serialize, Deserialize, Debug)]
pub struct BootstrapEvent {
    bootstrap_percent: i32,
    is_ready_for_traffic: bool,
    boostrap_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    blockage_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_msg: Option<String>,
}

impl BootstrapEvent {
    pub fn new(bootstrap_status: BootstrapStatus) -> Self {
        let mut percent = (bootstrap_status.as_frac() * 100.0).round() as i32;
        if bootstrap_status.ready_for_traffic() {
            percent = 100;
        }
        Self {
            bootstrap_percent: percent,
            is_ready_for_traffic: bootstrap_status.ready_for_traffic(),
            boostrap_status: bootstrap_status.to_string(),
            // TODO: implement blockage and error msg
            blockage_kind: Option::None,
            error_msg: Option::None,
        }
    }
}
