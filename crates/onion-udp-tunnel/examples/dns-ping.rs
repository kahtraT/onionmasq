/*
 * Requires a TURN server that's reachable over TCP from Tor exits.
*
 * Set TURN_SERVER to a host:port, and TURN_STATIC_AUTH_SECRET to
 * a random secret string you've generated.
 *
 * Use a turnserver.conf like the following, substituting your secret string:
 *
 * listening-port=3478
 * realm=untitled
 * use-auth-secret
 * static-auth-secret=YOUR_SECRET_STRING_GOES_HERE
 * no-udp
 * no-tcp-relay
 * no-tls
 * no-dtls
 * no-loopback-peers
 * no-multicast-peers
 * no-cli
 * no-rfc5780
 * no-stun-backward-compatibility
 * response-origin-only-with-rfc5780
 * syslog
 * verbose
 */

use arti_client::{IntoTorAddr, TorClient, TorClientConfig};
use onion_udp_tunnel::{
    TrySendError, TurnAuth, TurnConfig, UdpTunnel, UdpTunnelData, UdpTunnelError, UdpTunnelInOut,
};
use tokio::sync::mpsc;
use tokio::time::{sleep, Duration};

#[tokio::main]
async fn main() -> Result<(), Error> {
    env_logger::init();

    let tor_config = TorClientConfig::default();
    let turn_config = TurnConfig {
        tor_addr: std::env::var("TURN_SERVER")
            .expect("define TURN_SERVER as host:port")
            .into_tor_addr()?,
        auth: TurnAuth::Secret(
            std::env::var("TURN_AUTH_SECRET").expect("define a TURN_AUTH_SECRET"),
        ),
    };

    println!("Tor bootstrapping...");
    let tor = TorClient::create_bootstrapped(tor_config).await?;
    println!("ok! UdpTunnel starts now.");

    let mut tunnel = UdpTunnel::new(
        tor.isolated_client(),
        turn_config,
        UdpTunnelInOut {
            incoming_data_sender: datagram_dump_channel(),
            outgoing_queue_depth: 16,
        },
    );

    let dns_question =
        b"U\x0a\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x06google\x03com\x00\x00\x01\x00\x01";

    loop {
        // For testing, this will require two TURN allocations that each have two bindings
        send(
            &mut tunnel,
            UdpTunnelData {
                local_mapped_addr: "1.2.3.4:55555".parse()?,
                peer_addr: "8.8.8.8:53".parse()?,
                data: dns_question.to_vec(),
            },
        )
        .await;
        send(
            &mut tunnel,
            UdpTunnelData {
                local_mapped_addr: "3.4.5.6:55555".parse()?,
                peer_addr: "8.8.8.8:53".parse()?,
                data: dns_question.to_vec(),
            },
        )
        .await;
        send(
            &mut tunnel,
            UdpTunnelData {
                local_mapped_addr: "1.2.3.4:55555".parse()?,
                peer_addr: "1.1.1.1:53".parse()?,
                data: dns_question.to_vec(),
            },
        )
        .await;
        send(
            &mut tunnel,
            UdpTunnelData {
                local_mapped_addr: "3.4.5.6:55555".parse()?,
                peer_addr: "1.1.1.1:53".parse()?,
                data: dns_question.to_vec(),
            },
        )
        .await;
        sleep(Duration::from_secs(10)).await;
    }
}

#[derive(thiserror::Error, Debug)]
enum Error {
    #[error("{0}")]
    Tor(#[from] arti_client::Error),
    #[error("{0}")]
    TorAddr(#[from] arti_client::TorAddrError),
    #[error("{0}")]
    AddrParse(#[from] std::net::AddrParseError),
    #[error("{0}")]
    UdpTunnel(#[from] UdpTunnelError),
}

fn datagram_dump_channel() -> mpsc::Sender<UdpTunnelData> {
    let (sender, mut receiver) = mpsc::channel(32);
    tokio::task::spawn(async move {
        loop {
            let msg: UdpTunnelData = receiver.recv().await.unwrap();
            println!(
                "UDP incoming: peer {:?} -> mapped {:?}, {:?}",
                msg.peer_addr, msg.local_mapped_addr, msg.data
            );
        }
    });
    sender
}

async fn send(tunnel: &mut UdpTunnel, msg: UdpTunnelData) {
    println!(
        "UDP outgoing: mapped {:?} -> peer {:?}, {:?}",
        msg.local_mapped_addr, msg.peer_addr, msg.data
    );
    // Exercising both try_send and send
    match tunnel.try_send(msg) {
        Ok(()) => (),
        Err(TrySendError(msg)) => tunnel.send(msg).await,
    }
}
