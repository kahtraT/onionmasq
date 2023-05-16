#![warn(clippy::unwrap_used)]
#![warn(clippy::expect_used)]

pub mod accounting;
mod device;
mod dns;
pub mod errors;
mod isolation;
mod parser;
mod pcap;
mod proxy;
mod runtime;
mod scaffolding;
mod socket;
mod tuntap;

use arti_client::status::BootstrapEvents;
pub use arti_client::status::BootstrapStatus;
use arti_client::TorClient;
use device::VirtualDevice;
use dns::{DnsManager, LockedDnsCookies};
use futures::future::Either;
use futures::stream::StreamExt;
use onionmasq_device_testing::{AsyncDevice, PollableAsyncDevice};
use proxy::ArtiProxy;
use runtime::OnionTunnelArtiRuntime;
use smoltcp::{
    iface::{Interface, InterfaceBuilder, Routes},
    phy::Medium,
    wire::{IpAddress, IpCidr, Ipv4Address},
};
use std::collections::HashMap;
use std::sync::Mutex;
use std::{collections::BTreeMap, io, sync::Arc};
use tracing::{debug, error, trace, warn};

use crate::tuntap::AsyncTunTapInterface;
use crate::{parser::Parser, socket::TcpSocket};

use crate::errors::{TunnelError, TunnelResult};
use crate::parser::ParseResult;
use crate::pcap::OnionPcapSink;
pub use crate::scaffolding::TunnelScaffolding;
pub use arti_client::{config::TorClientConfigBuilder, TorClientConfig};
use futures::FutureExt;
use smoltcp::iface::SocketHandle;
use smoltcp::phy::{PcapMode, PcapWriter};
use smoltcp::socket::{Socket, TcpState};
use smoltcp::time::Instant;
pub use smoltcp::wire::IpEndpoint;
use tokio::sync::{oneshot, Notify};
use tokio::task::JoinHandle;

const ASYNC_DEVICE_BUFFER_SIZE: usize = 1500 * 4;

pub type IFace = Arc<
    Mutex<
        Interface<
            'static,
            PcapWriter<VirtualDevice<AsyncDevice<ASYNC_DEVICE_BUFFER_SIZE>>, OnionPcapSink>,
        >,
    >,
>;

/// Poll the smoltcp interface to make progress on it.
fn iface_poll(iface: &IFace) {
    #[allow(clippy::unwrap_used)]
    match iface.lock().unwrap().poll(Instant::now()) {
        Ok(_) | Err(smoltcp::Error::Exhausted) => {}
        Err(error) => {
            debug!("smoltcp poll error: {}", error)
        }
    }
}

pub struct OnionTunnel<S = ()>
where
    S: TunnelScaffolding,
{
    iface: IFace,
    pollable_adev: PollableAsyncDevice<AsyncTunTapInterface, ASYNC_DEVICE_BUFFER_SIZE>,
    arti: TorClient<OnionTunnelArtiRuntime<S>>,
    dns_cookies: Option<LockedDnsCookies>,
    scaffolding: Arc<S>,
    poll_notify: Arc<Notify>,
}

impl<S> OnionTunnel<S>
where
    S: TunnelScaffolding,
{
    async fn create_inner(
        scaffolding: S,
        device: AsyncTunTapInterface,
        arti_config: TorClientConfig,
        pcap_path: Option<String>,
    ) -> TunnelResult<Self> {
        // FIXME(eta): MTU?
        let (adev, pollable_adev) = AsyncDevice::new(device, Medium::Ip, 1500);

        let scaffolding = Arc::new(scaffolding);

        let rt = runtime::make_runtime(Arc::clone(&scaffolding)).await;
        let arti_builder = TorClient::with_runtime(rt).config(arti_config);
        let arti = arti_builder
            .create_unbootstrapped()
            .map_err(TunnelError::ArtiSetup)?;

        // Create our iface.
        let mut routes = Routes::new(BTreeMap::new());
        routes
            .add_default_ipv4_route(Ipv4Address::new(0, 0, 0, 1))
            .map_err(TunnelError::SmoltcpSetup)?;

        let pcap_sink = OnionPcapSink::new(pcap_path).map_err(TunnelError::PcapSetup)?;
        // FIXME(eta): The `PcapWriter` is used even if you don't write pcaps, which is a source of
        //             unnecessary overhead!
        let device = PcapWriter::new(VirtualDevice::new(adev), pcap_sink, PcapMode::Both);

        let iface_builder = InterfaceBuilder::new(device, Vec::new())
            .ip_addrs([IpCidr::new(IpAddress::v4(0, 0, 0, 1), 0)])
            .routes(routes)
            .any_ip(true);

        let iface = iface_builder.finalize();
        let iface = Arc::new(Mutex::new(iface));

        Ok(Self {
            arti,
            iface,
            pollable_adev,
            dns_cookies: None,
            scaffolding,
            poll_notify: Arc::new(Notify::new()),
        })
    }

    pub async fn create_with_fd(
        scaffolding: S,
        fd: i32,
        arti_config: TorClientConfig,
        pcap_path: Option<String>,
    ) -> TunnelResult<Self> {
        debug!("OnionTunnel::create_with_fd({fd}, {pcap_path:?})");
        let tuntap = match AsyncTunTapInterface::new_from_fd(fd) {
            Ok(v) => {
                debug!("successfully created tun interface");
                v
            }
            Err(e) => {
                warn!("couldn't create tun interface: {}", e);
                return Err(TunnelError::TunSetup(e));
            }
        };

        Self::create_inner(scaffolding, tuntap, arti_config, pcap_path).await
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub async fn new(
        scaffolding: S,
        iface_name: &str,
        arti_config: TorClientConfig,
    ) -> TunnelResult<Self> {
        debug!("OnionTunnel::new({iface_name:?})");
        let tun =
            AsyncTunTapInterface::new(iface_name, Medium::Ip).map_err(TunnelError::TunSetup)?;

        Self::create_inner(scaffolding, tun, arti_config, None).await
    }

    fn proxy(
        &mut self,
        socket: TcpSocket,
        source: IpEndpoint,
        dest: IpEndpoint,
    ) -> TunnelResult<JoinHandle<()>> {
        let isolation = match self.scaffolding.isolate(source, dest, 6) {
            Ok(v) => v,
            Err(e) => {
                socket.abort();
                return Err(TunnelError::ScaffoldingIsolation(e));
            }
        };
        let handle = socket.handle();
        trace!(
            "socket {}: new proxied connection {}->{}, isolation {isolation:?}",
            handle,
            source,
            dest
        );
        let scaff = Arc::clone(&self.scaffolding);
        #[allow(clippy::unwrap_used)]
        let mut proxy = ArtiProxy::new(
            socket.clone(),
            self.arti.clone(),
            self.dns_cookies.as_ref().unwrap().clone(),
            isolation,
            Arc::clone(&scaff),
            source,
            dest,
        );
        Ok(tokio::spawn(async move {
            match proxy.start().await {
                Ok(_) => {
                    trace!("socket {}: connection closed", handle);
                    socket.close();
                    scaff.on_socket_close(source, dest, None);
                }
                Err(e) => {
                    trace!("socket {}: connection failed: {}", handle, e);
                    socket.abort();
                    scaff.on_socket_close(source, dest, Some(e));
                }
            }
        }))
    }

    fn dns(&mut self) -> TunnelResult<JoinHandle<()>> {
        // Spawn the DNS manager service.
        let mut dns_manager = DnsManager::new(
            self.iface.clone(),
            self.poll_notify.clone(),
            self.scaffolding.clone(),
        )?;
        self.dns_cookies = Some(dns_manager.cookies());
        Ok(tokio::spawn(async move { dns_manager.start().await }))
    }

    pub async fn start(&mut self) -> TunnelResult<()> {
        self.start_with_receiver(None, None).await
    }

    pub async fn start_with_receiver(
        &mut self,
        exit_receiver: Option<oneshot::Receiver<()>>,
        mut bootstrap_done_sender: Option<oneshot::Sender<()>>,
    ) -> TunnelResult<()> {
        debug!("Starting tunnel...");
        let tc = self.arti.clone();
        let mut bootstrap_task = tokio::spawn(async move { tc.bootstrap().await }).fuse();

        let mut exit_receiver = match exit_receiver {
            Some(v) => Either::Left(v),
            None => Either::Right(futures::future::pending()),
        };

        // Spawn the DNS manager service.
        let dns_join_handle = self.dns()?;

        // reusable buffer
        let mut sockets = vec![];

        // stores joinhandles for spawned proxy tasks
        let mut proxy_handles: HashMap<SocketHandle, JoinHandle<()>> = HashMap::new();

        loop {
            // Do one poll to make sure we enqueue packets in the `VirtualDevice`'s queue.
            iface_poll(&self.iface);

            {
                #[allow(clippy::unwrap_used)]
                let mut iface_locked = self.iface.lock().unwrap();

                // Get all the enqueued packets, extract things that look like TCP SYN, and
                // make `TcpSocket`s for those packets.
                let device = iface_locked.device_mut().get_mut();
                device.inspect_packets(|packet| {
                    if let Some(tcp_socket) = Parser::parse(packet) {
                        sockets.push(tcp_socket);
                    }
                });

                // Also, make sure we remove old sockets that are closed.
                let handles_to_remove = iface_locked
                    .sockets()
                    .filter_map(|(h, s)| {
                        if let Socket::Tcp(tsock) = s {
                            if tsock.state() == TcpState::Closed {
                                if let Some(task) = proxy_handles.get(&h) {
                                    if task.is_finished() {
                                        trace!("socket {}: garbage collecting closed socket", h);
                                        proxy_handles.remove(&h);
                                    } else {
                                        trace!("socket {}: waiting for task to finish still", h);
                                        return None;
                                    }
                                } else {
                                    trace!(
                                        "socket {}: garbage collecting closed socket (no task)",
                                        h
                                    );
                                }
                                return Some(h);
                            }
                        }
                        None
                    })
                    .collect::<Vec<_>>();

                for hdl in handles_to_remove {
                    iface_locked.remove_socket(hdl);
                }
            }

            // Start proxying all the sockets we made. This registers them with `smoltcp`, ensuring
            // there's a corresponding listening socket for every TCP SYN we observed.`
            for ParseResult {
                source,
                dest,
                socket,
            } in sockets.drain(..)
            {
                let socket = TcpSocket::new(self.iface.clone(), self.poll_notify.clone(), socket);
                let handle = socket.handle();
                match self.proxy(socket, source, dest) {
                    Ok(v) => {
                        if proxy_handles.insert(handle, v).is_some() {
                            // I think smoltcp's socket handles are based on the index of the socket
                            // in smoltcp's internal backing store, so they could overlap like this.
                            // Let's just log this for now.
                            error!(
                                "{}->{}: displaced an older socket in proxy_handles!",
                                source, dest
                            );
                        }
                    }
                    Err(e) => {
                        trace!("{}->{}: failed to proxy: {}", source, dest, e);
                        // TODO(eta): maybe this error type should be `TunnelError`
                        self.scaffolding.on_socket_close(
                            source,
                            dest,
                            Some(io::Error::new(io::ErrorKind::Other, e.to_string())),
                        );
                    }
                }
            }

            // Now we've registered the sockets, we can let smoltcp have the packets we just
            // looked at.
            #[allow(clippy::unwrap_used)]
            self.iface
                .lock()
                .unwrap()
                .device_mut()
                .get_mut()
                .done_inspecting();
            iface_poll(&self.iface);

            #[allow(clippy::unwrap_used)]
            let poll_delay = self
                .iface
                .lock()
                .unwrap()
                .poll_delay(Instant::now())
                .filter(|x| {
                    if x.total_micros() == 0 {
                        // We're allowed to ignore these, and smoltcp has a habit of locking up and
                        // getting us to poll it forever, so how about we just don't?
                        trace!("mainloop got a poll_delay of zero from smoltcp!");
                        false
                    } else {
                        true
                    }
                })
                .map(|x| Either::Left(tokio::time::sleep(std::time::Duration::from(x))))
                .unwrap_or_else(|| Either::Right(futures::future::pending::<()>()));

            tokio::select! {
                _ = poll_delay => {
                    // poll delay elapsed
                }
                _ = self.poll_notify.notified() => {
                    // some other task wanted us to do a poll
                }
                res = self.pollable_adev.next() => {
                    // PollableAsyncDevice did something; check for an I/O error.
                    // If it returns None, panic; this can only happen if we polled it after
                    // it returned an error (impossible).
                    #[allow(clippy::expect_used)]
                    res
                        .expect("PollableAsyncDevice returned None")
                        .map_err(TunnelError::TunIo)?;
                }
                _ = &mut exit_receiver => {
                    debug!("Shutting down proxy due to exit receiver ({} handles)", proxy_handles.len());
                    dns_join_handle.abort();
                    for (_, task) in proxy_handles {
                        task.abort()
                    }
                    return Ok(());
                }
                bootstrap_ret = &mut bootstrap_task => {
                    match bootstrap_ret {
                        Ok(Ok(_)) => {
                            debug!("Arti bootstrapping complete.");
                            if let Some(s) = bootstrap_done_sender.take() {
                                let _ = s.send(());
                            }
                        },
                        Ok(Err(e)) => return Err(TunnelError::BootstrapFailure(e)),
                        Err(e) => {
                            // Propagate a panic in the bootstrapping to this thread.
                            if e.is_panic() {
                                std::panic::resume_unwind(e.into_panic());
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn get_bootstrap_events(&mut self) -> BootstrapEvents {
        self.arti.bootstrap_events()
    }
}
