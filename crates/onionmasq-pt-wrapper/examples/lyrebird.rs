use log::{info, LevelFilter};
use onionmasq_pt_wrapper::{start_transport, TransportKind};

fn main() {
    pretty_env_logger::formatted_builder()
        .filter_level(LevelFilter::Debug)
        .parse_default_env()
        .init();

    start_transport(
        TransportKind::Obfs4,
        "127.0.0.1:4000".parse().unwrap(),
        "/tmp/lyrebird/",
    )
    .unwrap();
    info!("Listening on port 4000 for SOCKS connections");
    loop {
        std::thread::park()
    }
}
