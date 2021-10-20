use std::collections::BTreeMap;
use std::fs::File;

use simple_logger::SimpleLogger;

extern crate clap;
use clap::{App, Arg};

extern crate smoltcp;
use smoltcp::iface::{InterfaceBuilder, NeighborCache};
use smoltcp::phy::{Medium, PcapMode, PcapWriter, TunTapInterface};
use smoltcp::wire::{EthernetAddress, IpAddress, IpCidr};

mod mac;
use mac::*;

mod devices;
use devices::*;

fn main() {
    // Setup our logger.
    SimpleLogger::new().env().init().unwrap();

    // We use Clap for handling arguments to our process.
    let matches = App::new("Onionmasq")
        .bin_name("onionmasq")
        .about(env!("CARGO_PKG_DESCRIPTION"))
        .version(env!("CARGO_PKG_VERSION"))
        .author(env!("CARGO_PKG_AUTHORS"))
        .arg(
            Arg::with_name("mac")
                .long("mac")
                .value_name("ADDRESS")
                .help("Specify MAC address to use for the virtual Ethernet interface")
                .default_value("02:00:00:00:00:01")
                .takes_value(true),
        )
        .arg(
            Arg::with_name("driver")
                .long("driver")
                .help("Specify interface driver to use")
                .takes_value(true)
                .default_value("tun")
                .possible_values(&["tun", "tap"])
                .value_name("DRIVER"),
        )
        .arg(
            Arg::with_name("pcap")
                .long("pcap")
                .help("Specify filename for PCAP packet trace")
                .takes_value(true)
                .value_name("FILENAME"),
        )
        .arg(
            Arg::with_name("interface")
                .required(true)
                .takes_value(true)
                .index(1)
                .default_value("onion0")
                .help("Specify the interface to listen on"),
        )
        .get_matches();

    // Which interface do we use?
    let interface_name = matches.value_of("interface").unwrap();

    // Do we prefer TAP over TUN as interface? Use Tun as default.
    let interface_type = if matches.is_present("tap") {
        Medium::Ethernet
    } else {
        Medium::Ip
    };

    // Create our device.
    let device = TunTapInterface::new(&interface_name, interface_type).unwrap();

    /*
    // Do we need to store a PCAP trace?
    if let Some(pcap_filename) = matches.value_of("pcap") {
        let pcap_writer = File::create(pcap_filename).expect("Unable to create PCAP file");

        device = PcapWriter::new(device, pcap_writer, PcapMode::Both);
    }
    */

    // Create our interface.
    let mut interface_builder = InterfaceBuilder::new(device)
        .ip_addrs([IpCidr::new(IpAddress::v4(192, 168, 69, 1), 24)])
        .any_ip(true);

    // Create a BTreeMap-backed NeighborCache for ARP.
    let neighbor_cache = NeighborCache::new(BTreeMap::new());

    if interface_type == Medium::Ethernet {
        // Enable the NeighborCache if we are an ethernet device.
        interface_builder = interface_builder.neighbor_cache(neighbor_cache);

        // Configure our Ethernet address (MAC address).
        let mac = matches
            .value_of("mac")
            .unwrap()
            .parse::<MacAddress>()
            .unwrap();

        let ethernet_address = EthernetAddress(mac.address());

        interface_builder = interface_builder.hardware_addr(ethernet_address.into());
    }

    // Finalize our interface.
    let interface = interface_builder.finalize();

    /*
    let interface_ip_addresses = [
    ];
    let tap_interface = TapInterface::new(interface_name).unwrap();
    let tap_interface_fd = tap_interface.as_raw_fd();

    let mut interface = EthernetInterfaceBuilder::new(tap_interface)
        .ethernet_addr(ethernet_address)
        .neighbor_cache(neighbor_cache)
        .ip_addrs(interface_ip_addresses)
        .any_ip(true)
        .finalize();

    let mut sockets = SocketSet::new(vec![]);

    println!("Listening on {}", interface_name);

    loop {
        let timestamp = Instant::now();

        match interface.poll(&mut sockets, timestamp) {
            Ok(_) => {}
            Err(error) => {
                log::debug!("poll error: {}", error);
            }
        }

        log::info!("Loop ...");

        wait(tap_interface_fd, interface.poll_delay(&sockets, timestamp)).expect("wait error");
    }
    */
}
