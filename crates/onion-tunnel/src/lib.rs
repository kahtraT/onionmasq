mod device;
mod dns;
#[cfg(target_os = "linux")]
mod netlink;
mod parser;
mod pcap;
mod proxy;
mod runtime;
mod socket;
mod tuntap;

use arti_client::status::BootstrapEvents;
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
use std::os::unix::io::RawFd;
use std::{
    collections::BTreeMap,
    io,
    io::Error,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast::Receiver;
use tracing::{debug, error, info, trace, warn};

use crate::tuntap::AsyncTunTapInterface;
use crate::{parser::Parser, socket::TcpSocket};

use crate::pcap::OnionPcapSink;
pub use arti_client::{config::TorClientConfigBuilder, TorClientConfig};
use smoltcp::phy::{PcapMode, PcapWriter};
use smoltcp::socket::{Socket, TcpState};
use smoltcp::time::Instant;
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
pub fn iface_poll(iface: &IFace) {
    match iface.lock().unwrap().poll(Instant::now()) {
        Ok(_) | Err(smoltcp::Error::Exhausted) => {}
        Err(error) => {
            debug!("smoltcp poll error: {}", error)
        }
    }
}

pub struct OnionTunnel {
    iface_name: String,
    iface: IFace,
    pollable_adev: PollableAsyncDevice<AsyncTunTapInterface, ASYNC_DEVICE_BUFFER_SIZE>,
    arti: TorClient<OnionTunnelArtiRuntime>,
    dns_cookies: Option<LockedDnsCookies>,
}

impl OnionTunnel {
    async fn create_inner<F>(
        protect: F,
        iface_name: &str,
        device: AsyncTunTapInterface,
        arti_config: TorClientConfig,
        pcap_path: Option<String>,
    ) -> Result<Self, Error>
    where
        F: Fn(RawFd) -> io::Result<()> + Send + Sync + 'static,
    {
        // FIXME(eta): MTU?
        let (adev, pollable_adev) = AsyncDevice::new(device, Medium::Ip, 1500);

        let rt = runtime::make_runtime(protect).await;
        let arti_builder = TorClient::with_runtime(rt).config(arti_config);
        let arti = arti_builder.create_unbootstrapped().unwrap();

        // Create our iface.
        let mut routes = Routes::new(BTreeMap::new());
        routes
            .add_default_ipv4_route(Ipv4Address::new(0, 0, 0, 1))
            .expect("Unable to add default IPv4 route");

        let pcap_sink = OnionPcapSink::new(pcap_path)?;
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
            iface_name: iface_name.to_string(),
            iface,
            pollable_adev,
            dns_cookies: None,
        })
    }

    pub async fn create_with_fd<F>(
        protect: F,
        iface_name: &str,
        fd: i32,
        arti_config: TorClientConfig,
        pcap_path: Option<String>,
    ) -> Result<Self, Error>
    where
        F: Fn(RawFd) -> io::Result<()> + Send + Sync + 'static,
    {
        debug!(
            "OnionTunnel create_with_fd {} pcap_path {:?}",
            &iface_name, pcap_path
        );
        let tuntap = match AsyncTunTapInterface::new_from_fd(fd) {
            Ok(v) => {
                debug!("successfully created tun interface");
                v
            }
            Err(e) => {
                warn!("couldn't create tun interface: {}", e);
                return Err(e);
            }
        };

        Self::create_inner(protect, iface_name, tuntap, arti_config, pcap_path).await
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub async fn new<F>(protect: F, iface_name: &str, arti_config: TorClientConfig) -> Self
    where
        F: Fn(RawFd) -> io::Result<()> + Send + Sync + 'static,
    {
        let tun =
            AsyncTunTapInterface::new(iface_name, Medium::Ip).expect("Unable to create TUN iface");

        Self::create_inner(protect, iface_name, tun, arti_config, None)
            .await
            .expect("create failed")
    }

    fn proxy(&mut self, socket: TcpSocket) -> JoinHandle<()> {
        info!(
            "New proxied connection to {}:{}",
            socket.dest().0,
            socket.dest().1
        );
        let mut proxy = ArtiProxy::new(
            socket.clone(),
            self.arti.clone(),
            self.dns_cookies.as_ref().unwrap().clone(),
        );
        tokio::spawn(async move {
            match proxy.start().await {
                Ok(_) => {
                    info!(
                        "Proxied connection to {}:{} closed.",
                        socket.dest().0,
                        socket.dest().1
                    );
                    socket.close();
                }
                Err(e) => {
                    warn!(
                        "Proxied connection to {}:{} failed: {}",
                        socket.dest().0,
                        socket.dest().1,
                        e
                    );
                    socket.abort();
                }
            }
        })
    }

    fn dns(&mut self) -> JoinHandle<()> {
        // Spawn the DNS manager service.
        let mut dns_manager = DnsManager::new(self.iface.clone());
        self.dns_cookies = Some(dns_manager.cookies());
        tokio::spawn(async move { dns_manager.start().await })
    }

    pub async fn start(&mut self) {
        self.start_with_receiver(None).await
    }

    pub async fn start_with_receiver(&mut self, mut exit_receiver: Option<Receiver<i32>>) {
        info!("Starting onion tunnel on TUN iface {}", self.iface_name);
        let tc = self.arti.clone();
        tokio::spawn(async move {
            info!("Bootstrapping Arti...");
            match tc.bootstrap().await {
                Ok(_) => info!("Bootstrapping complete."),
                Err(e) => error!("Failed to bootstrap: {}", e),
            }
        });

        // Spawn the DNS manager service.
        let dns_join_handle = self.dns();

        // reusable buffer
        let mut sockets = vec![];

        // stores joinhandles for spawned proxy tasks
        let mut proxy_handles = vec![];

        loop {
            // Do one poll to make sure we enqueue packets in the `VirtualDevice`'s queue.
            iface_poll(&self.iface);

            {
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
                                trace!(
                                    "garbage collecting closed socket {} -> {}",
                                    tsock.local_endpoint(),
                                    tsock.remote_endpoint()
                                );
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
            for socket in sockets.drain(..) {
                let socket = TcpSocket::new(self.iface.clone(), socket);
                proxy_handles.push(self.proxy(socket));
            }

            // Now we've registered the sockets, we can let smoltcp have the packets we just
            // looked at.
            self.iface
                .lock()
                .unwrap()
                .device_mut()
                .get_mut()
                .done_inspecting();
            iface_poll(&self.iface);

            let poll_delay = self
                .iface
                .lock()
                .unwrap()
                .poll_delay(Instant::now())
                .map(|x| Either::Left(tokio::time::sleep(std::time::Duration::from(x))))
                .unwrap_or_else(|| Either::Right(futures::future::pending::<()>()));

            // Garbage collect proxy handles that point to closed tasks.
            proxy_handles.retain(|x| !x.is_finished());

            if let Some(receiver) = exit_receiver.as_mut() {
                tokio::select! {
                    _ = poll_delay => {
                        // poll delay elapsed
                    }
                    res = self.pollable_adev.next() => {
                        res.expect("asyncdevice error").expect("what");
                        // asyncdevice did something
                    }
                    _ = receiver.recv() => {
                        debug!("force closing: dns");
                        dns_join_handle.abort();
                        for handle in proxy_handles {
                            debug!("force closing: proxy");
                            handle.abort()
                        }
                        // FIXME: we need to close arti as well
                        return;
                    }
                }
            } else {
                tokio::select! {
                    _ = poll_delay => {
                        // poll delay elapsed
                    }
                    res = self.pollable_adev.next() => {
                        res.expect("asyncdevice error").expect("what");
                        // asyncdevice did something
                    }
                }
            }
        }
    }

    pub fn get_bootstrap_events(&mut self) -> BootstrapEvents {
        self.arti.bootstrap_events()
    }
}
