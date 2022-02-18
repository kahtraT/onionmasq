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
    next_v4_cookie: Ipv4Addr,
}

impl DnsCookies {
    fn new() -> Self {
        Self {
            cookies: HashMap::new(),
            next_v4_cookie: Ipv4Addr::new(1, 0, 0, 0),
        }
    }

    fn next_v4(&mut self, cookie: String) -> Ipv4Addr {
        self.cookies.insert(self.next_v4_cookie.into(), cookie);
        let current = self.next_v4_cookie;

        // XXX: This is obviously problematic, it needs to be bounded.
        let u_addr: u32 = self.next_v4_cookie.into();
        self.next_v4_cookie = (u_addr + 1).into();

        current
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

    fn build_answer(&mut self, query: &dns_message_parser::Dns) -> dns_message_parser::Dns {
        let q = query.questions.get(0).unwrap();
        let cookie = self
            .cookies
            .lock()
            .unwrap()
            .next_v4(q.domain_name.to_string().clone());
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
        dns_message_parser::Dns {
            id: query.id,
            flags,
            questions: Vec::new(),
            answers: vec![rr],
            authorities: Vec::new(),
            additionals: Vec::new(),
        }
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
                                info!("DNS Question: {} from {}", p, endpoint);
                                let reply = self.build_answer(&p);
                                let _ = self.listener_udp_v4.send(reply.encode().unwrap().as_ref(), endpoint);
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
