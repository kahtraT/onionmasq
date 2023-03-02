//! Types for integrating the tunnel into end-user applications.

pub use arti_client::IsolationToken;
use smoltcp::wire::IpEndpoint;
use std::io;
use std::net::SocketAddr;
use std::os::fd::RawFd;

/// Support functions used to integrate an [`OnionTunnel`] into its environment.
///
/// An `OnionTunnel` can be parameterized on a type implementing this trait in
/// order to extend the tunnel's functionality.
///
/// The unit type `()` may be used if no scaffolding is required.
pub trait TunnelScaffolding: Send + Sync + 'static {
    /// Indicate to the underlying OS that the provided socket should not go via the TUN device.
    ///
    /// This function is called after `socket()` but before `connect()` with the file descriptor
    /// of the socket to be protected, as well as the intended destination address of the socket.
    ///
    /// This function is useful if you're running the tunnel in a network configuration where
    /// all traffic goes via the tunnel, as you need some way to make sure the tunnel doesn't use
    /// itself for connections to the Tor network.
    fn protect(&self, fd: RawFd, addr: &SocketAddr) -> io::Result<()> {
        let _ = fd;
        let _ = addr;
        Ok(())
    }

    /// Return an 'isolation key' to be used for a new TCP connection between the provided
    /// endpoints.
    ///
    /// An isolation key is an arbitrary 64-bit unsigned integer. Connections with the same
    /// isolation key will be allowed to share Tor circuits (and will thus probably appear to
    /// be coming from the same exit node IP address). Care will be taken to ensure connections
    /// with two different isolation keys do not share circuits.
    ///
    /// However, if `None` is returned from this function, the connection will be able to use any
    /// Tor circuit.
    fn isolate(&self, src: IpEndpoint, dst: IpEndpoint) -> io::Result<Option<u64>> {
        let _ = src;
        let _ = dst;
        Ok(None)
    }
}

impl TunnelScaffolding for () {}
