/*
 * Requires a TURN server that's reachable over TCP from Tor exits.
 *
 * Set TURN_SERVER to a host:port, and TURN_STATIC_AUTH_SECRET to
 * a random secret string you've generated.
 */

use arti_client::{IntoTorAddr, TorClient, TorClientConfig};
use std::net::SocketAddr;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio::time::{sleep, Duration};
use turn_tcp_client::proto::REQUESTED_FAMILY_IPV4;
use turn_tcp_client::{
    allocation::{TurnAllocation, TurnAllocationRead},
    auth::TurnAuth,
    proto::{TurnTcpRead, TurnTcpWrite},
};

#[tokio::main]
async fn main() {
    env_logger::init();

    let tor_config = TorClientConfig::default();
    let tor_addr = std::env::var("TURN_SERVER")
        .expect("define TURN_SERVER as host:port")
        .into_tor_addr()
        .unwrap();
    let turn_auth =
        TurnAuth::Secret(std::env::var("TURN_AUTH_SECRET").expect("define a TURN_AUTH_SECRET"));

    println!("Tor bootstrapping...");
    let tor = TorClient::create_bootstrapped(tor_config).await.unwrap();

    println!("Connecting TURN client...");
    let (reader, writer) = tor.connect(tor_addr).await.unwrap().split();
    let mut writer = TurnTcpWrite::new(writer);
    let mut reader = TurnTcpRead::new(reader);

    println!("Allocating...");
    let mut alloc = TurnAllocation::new(
        &mut writer,
        &mut reader,
        &turn_auth,
        REQUESTED_FAMILY_IPV4,
        Instant::now(),
    )
    .await
    .unwrap();
    println!(
        "Allocation complete, relayed address is {:?}",
        alloc.relayed_address()
    );

    let (signal_sender, mut signal_receiver) = mpsc::channel(16);
    tokio::spawn(async move {
        loop {
            match TurnAllocation::read(&mut reader)
                .await
                .expect("TURN reader error")
            {
                TurnAllocationRead::Signal(s) => {
                    signal_sender.send(s).await.unwrap();
                }
                TurnAllocationRead::ChannelData(channel, data) => {
                    println!("UDP in <- {:?}, {:?}", channel, data);
                }
            }
        }
    });

    let dns_question =
        b"U\x0a\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x06google\x03com\x00\x00\x01\x00\x01";

    loop {
        while let Ok(signal) = signal_receiver.try_recv() {
            println!("Handling reader signal");
            alloc.handle_signal(signal, Instant::now()).unwrap();
        }
        for peer in [
            "8.8.8.8:53".parse::<SocketAddr>().unwrap(),
            "8.8.4.4:53".parse::<SocketAddr>().unwrap(),
            "1.1.1.1:53".parse::<SocketAddr>().unwrap(),
            "1.0.0.1:53".parse::<SocketAddr>().unwrap(),
            "9.9.9.9:53".parse::<SocketAddr>().unwrap(),
        ] {
            let status = alloc
                .send(&mut writer, Instant::now(), peer, dns_question)
                .await
                .unwrap();
            println!(
                "UDP out -> peer {:?} {:?}, {:?}",
                peer, status.info.number, dns_question
            );
        }
        sleep(Duration::from_secs(10)).await;
    }
}
