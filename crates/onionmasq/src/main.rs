use crate::netlink::Netlink;
use log::{info, warn};
use onion_tunnel::{IpEndpoint, OnionTunnel, TunnelScaffolding};
use simple_proc_net::ProcNetEntry;
use std::io;
use std::net::SocketAddr;
use std::os::fd::RawFd;
use tokio::runtime::Handle;
use tracing_subscriber::FmtSubscriber;

mod netlink;

struct NetlinkScaffolding {
    netlink: Netlink,
    rt: Handle,
}

impl TunnelScaffolding for NetlinkScaffolding {
    fn protect(&self, _: RawFd, addr: &SocketAddr) -> io::Result<()> {
        // HACK(eta): protect() isn't async, so we just block. Oh well!
        tokio::task::block_in_place(|| {
            if let Err(e) = self
                .rt
                .block_on(self.netlink.add_passthrough_route(&addr.ip().into()))
            {
                warn!("adding netlink passthrough route failed: {}", e);
            }
        });
        Ok(())
    }
    fn isolate(&self, src: IpEndpoint, dst: IpEndpoint, ip_proto: u8) -> io::Result<u64> {
        let iter = match ip_proto {
            6 => ProcNetEntry::tcp4()?.chain(ProcNetEntry::tcp6()?),
            17 => ProcNetEntry::udp4()?.chain(ProcNetEntry::udp6()?),
            x => panic!("unknown ip_proto {x}"),
        };
        for entry in iter {
            match entry? {
                Ok(v) => {
                    if IpEndpoint::from(v.local_addr) == src
                        && IpEndpoint::from(v.remote_addr) == dst
                    {
                        info!("isolated {src} -> {dst} proto {ip_proto} as {}", v.uid);
                        return Ok(v.uid as u64);
                    }
                }
                Err(e) => {
                    warn!("Failed to parse /proc line: {}", e.offending_line);
                    warn!("Error encountered: {}", e.error);
                }
            }
        }
        warn!("no isolation found for {src} -> {dst} proto {ip_proto}");
        Ok(0)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    FmtSubscriber::builder()
        .with_env_filter("info,smoltcp=debug,onion_tunnel=trace,arti_client=debug,tor_chanmgr=debug,tor_proto=debug")
        .init();

    info!("Starting tunnel on interface 'onion0'...");

    let scaffolding = NetlinkScaffolding {
        netlink: Netlink::new().await,
        rt: Handle::current(),
    };

    #[cfg(target_os = "linux")]
    let mut onion_tunnel = OnionTunnel::new(scaffolding, "onion0", Default::default()).await?;

    #[cfg(target_os = "linux")]
    tokio::select! {
        _ = onion_tunnel.run() => (),
        _ = tokio::signal::ctrl_c() => {
            info!("Received ^C; stopping tunnel.");
        }
    };

    Ok(())
}
