use core::cell::RefCell;

use std::os::unix::io::AsRawFd;

use simple_logger::SimpleLogger;

extern crate clap;
use clap::{App, Arg};

extern crate log;
use log::debug;

extern crate smoltcp;
use smoltcp::iface::{InterfaceBuilder};
use smoltcp::phy::{wait as phy_wait, Medium, TunTapInterface};
use smoltcp::socket::SocketSet;
use smoltcp::time::Instant;

mod net;
use net::*;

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

    // Create our device.
    let device = TunTapInterface::new(&interface_name, Medium::Ip).unwrap();
    let device_fd = device.as_raw_fd();

    // Create our packet observer.
    let observer = RefCell::new(DevicePacketObserver::new());

    // Create our virtual device.
    let device = VirtualDevice::new(device, observer);

    // Create our interface.
    let interface_builder = InterfaceBuilder::new(device).ip_addrs([]).any_ip(true);

    // Finalize our interface.
    let mut interface = interface_builder.finalize();

    // Our sockets.
    let mut sockets = SocketSet::new(vec![]);

    log::info!("Starting main loop");

    loop {
        let timestamp = Instant::now();

        // The first poll stores the packets in the device buffers.
        log::info!("First poll");

        match interface.poll(&mut sockets, timestamp) {
            Ok(_) => {}
            Err(error) => {
                debug!("Poll error: {}", error)
            }
        }

        // The second poll actually moves things forward.
        log::info!("Second poll");

        match interface.poll(&mut sockets, timestamp) {
            Ok(_) => {}
            Err(error) => {
                debug!("Poll error: {}", error)
            }
        }

        log::info!("Wait");
        phy_wait(device_fd, interface.poll_delay(&sockets, timestamp)).expect("wait error");
    }
}
