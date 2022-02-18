use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};

use futures::stream::StreamExt;
use log::{error, info};
use smoltcp::{
    socket::{UdpPacketMetadata, UdpSocketBuffer},
    wire::IpAddress,
};

use crate::socket::UdpSocket;

pub type LockedDnsCookies = Arc<Mutex<DnsCookies>>;

pub struct DnsCookies {
    cookies: HashMap<IpAddress, String>,
}

impl DnsCookies {
    fn new() -> Self {
        Self {
            cookies: HashMap::new(),
        }
    }

    fn add(&mut self, addr: IpAddress, cookie: String) {
        self.cookies.insert(addr, cookie);
    }

    pub fn get(&self, addr: &IpAddress) -> Option<&String> {
        self.cookies.get(addr)
    }
}

pub struct DnsManager {
    listener_udp_v4: UdpSocket,

    cookies: LockedDnsCookies,
}

impl DnsManager {
    pub fn new(iface: crate::socket::IFace) -> Self {
        let rx_buffer = UdpSocketBuffer::new(vec![UdpPacketMetadata::EMPTY], vec![0; 4096]);
        let tx_buffer = UdpSocketBuffer::new(vec![UdpPacketMetadata::EMPTY], vec![0; 4096]);

        let socket = smoltcp::socket::UdpSocket::new(rx_buffer, tx_buffer);

        let mut listener_udp_v4 = UdpSocket::new(iface, socket);
        listener_udp_v4.bind(IpAddress::v4(10, 42, 42, 53), 53);

        Self {
            listener_udp_v4,
            cookies: Arc::new(Mutex::new(DnsCookies::new())),
        }
    }

    pub fn cookies(&self) -> Arc<Mutex<DnsCookies>> {
        self.cookies.clone()
    }

    pub async fn start(&mut self) {
        info!("Starting DNS manager");

        loop {
            tokio::select! {
                r = self.listener_udp_v4.next() => match r {
                    Some((payload, endpoint)) => {
                        let ret = dns_message_parser::Dns::decode(payload);
                        match ret {
                            Ok(p) => {
                                let cookie = Ipv4Addr::new(10, 42, 42, 254);
                                let q = p.questions.get(0).unwrap();
                                info!("DNS Question: {} from {}", q, endpoint);
                                let a = dns_message_parser::rr::A {
                                    domain_name: q.domain_name.clone(),
                                    ttl: 10,
                                    ipv4_addr: cookie,
                                };
                                let rr = dns_message_parser::rr::RR::A(a);
                                let flags = dns_message_parser::Flags {
                                    qr: true,
                                    opcode: dns_message_parser::Opcode::Query,
                                    aa: true,
                                    tc: false,
                                    rd: true,
                                    ra: false,
                                    ad: false,
                                    cd: false,
                                    rcode: dns_message_parser::RCode::NoError,
                                };
                                let reply = dns_message_parser::Dns {
                                    id: p.id,
                                    flags,
                                    questions: Vec::new(),
                                    answers: vec![rr],
                                    authorities: Vec::new(),
                                    additionals: Vec::new(),
                                };
                                let _ = self.listener_udp_v4.send(reply.encode().unwrap().as_ref(), endpoint);
                                self.cookies.lock().unwrap().add(cookie.into(), q.domain_name.to_string().clone());
                            }
                            Err(e) => error!("Unable to parse DNS request: {}", e),
                        }
                    }
                    None => break,
                }
            }
        }
    }
}
