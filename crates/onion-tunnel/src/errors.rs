//! Error handling.

use std::io;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TunnelError {
    #[error("Failed to set up Arti client: {0}")]
    ArtiSetup(#[source] arti_client::Error),
    #[error("Failed to set up smoltcp stack: {0}")]
    SmoltcpSetup(#[source] smoltcp::Error),
    #[error("TUN interface setup failed: {0}")]
    TunSetup(#[source] io::Error),
    #[error("Failed to open pcap dump file: {0}")]
    PcapSetup(#[source] io::Error),
    #[error("TUN interface I/O error: {0}")]
    TunIo(#[source] io::Error),
    #[error("Failed to get isolation from scaffolding: {0}")]
    ScaffoldingIsolation(#[source] io::Error),
}

pub type TunnelResult<T> = Result<T, TunnelError>;
