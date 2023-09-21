//! Error handling.

use arti_client::config::{BridgeParseError, ConfigBuildError};
pub use arti_client::Error as ArtiError;
pub use arti_client::ErrorKind as ArtiErrorKind;
pub use arti_client::HasKind;
use std::io;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TunnelError {
    #[error("Failed to set up Arti client: {0}")]
    ArtiSetup(#[source] ArtiError),
    #[error("TUN interface setup failed: {0}")]
    TunSetup(#[source] io::Error),
    #[error("Failed to open pcap dump file: {0}")]
    PcapSetup(#[source] io::Error),
    #[error("Failed to set up pluggable transports: {0}")]
    PtSetup(#[source] io::Error),
    #[error("Failed to set up pluggable transports: {0}")]
    PtSetupGo(String),
    #[error("TUN interface I/O error: {0}")]
    TunIo(#[source] io::Error),
    #[error("Bad bridge line: {0}")]
    BadBridgeLine(#[source] BridgeParseError),
    #[error("Failed to build Arti configuration: {0}")]
    ArtiConfig(#[source] ConfigBuildError),
    #[error("Failed to get isolation from scaffolding: {0}")]
    ScaffoldingIsolation(#[source] io::Error),
    #[error("Failed to connect to Tor network: {0}")]
    BootstrapFailure(#[source] arti_client::Error),
}

pub type TunnelResult<T> = Result<T, TunnelError>;
