use smoltcp::iface::SocketHandle;

pub struct ArtiProxy {
    tcp_handle: SocketHandle,
}

impl ArtiProxy {
    pub fn new(tcp_handle: SocketHandle) -> Self {
        Self { tcp_handle }
    }
}
