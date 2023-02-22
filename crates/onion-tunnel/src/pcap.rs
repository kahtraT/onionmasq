//! Facilities for capturing packets to a pcap file.

use std::fs::File;
use std::io;

/// A smoltcp `PcapSink`.
pub enum OnionPcapSink {
    Dummy,
    File(File),
}

impl OnionPcapSink {
    pub fn new(pcap_path: Option<String>) -> io::Result<Self> {
        Ok(if let Some(path) = pcap_path {
            let f = File::create(path)?;
            Self::File(f)
        } else {
            Self::Dummy
        })
    }
}

impl io::Write for OnionPcapSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            OnionPcapSink::Dummy => Ok(buf.len()),
            OnionPcapSink::File(f) => io::Write::write(f, buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            OnionPcapSink::Dummy => Ok(()),
            OnionPcapSink::File(f) => io::Write::flush(f),
        }
    }
}
