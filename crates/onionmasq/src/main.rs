use crate::netlink::Netlink;
use log::{info, warn};
use onion_tunnel::{OnionTunnel, TunnelScaffolding};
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
    fn protect(&self, _: RawFd, addr: &SocketAddr) -> std::io::Result<()> {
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
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    FmtSubscriber::builder()
        .with_env_filter("info,smoltcp=trace,onion_tunnel=trace,arti_client=debug,tor_chanmgr=debug,tor_proto=debug")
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
