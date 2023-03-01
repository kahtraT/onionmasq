use crate::netlink::Netlink;
use log::{info, warn};
use onion_tunnel::OnionTunnel;
use tracing_subscriber::FmtSubscriber;

mod netlink;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    FmtSubscriber::builder()
        .with_env_filter("info,smoltcp=trace,onion_tunnel=trace,arti_client=debug,tor_chanmgr=debug,tor_proto=debug")
        .init();

    info!("Starting tunnel on interface 'onion0'...");

    let rt = tokio::runtime::Handle::current();

    let netlink = Netlink::new().await;

    #[cfg(target_os = "linux")]
    let mut onion_tunnel = OnionTunnel::new(
        move |_, addr| {
            // HACK(eta): protect() isn't async, so we just block. Oh well!
            tokio::task::block_in_place(|| {
                if let Err(e) = rt.block_on(netlink.add_passthrough_route(&addr.ip().into())) {
                    warn!("adding netlink passthrough route failed: {}", e);
                }
            });
            Ok(())
        },
        "onion0",
        Default::default(),
    )
    .await?;

    #[cfg(target_os = "linux")]
    tokio::select! {
        _ = onion_tunnel.start() => (),
    };

    Ok(())
}
