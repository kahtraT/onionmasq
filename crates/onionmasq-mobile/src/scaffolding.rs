//! A [`TunnelScaffolding`] implementation for the Android platform.

use crate::OnionmasqMobile;
use jni::objects::JValue;
use jni::sys::{jboolean, jint};
use onion_tunnel::{IpEndpoint, TunnelScaffolding};
use std::io;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::os::fd::RawFd;
use tokio::sync::mpsc;
use tracing::{debug, error, trace, warn};

pub struct AndroidScaffolding {
    /// This is only mpsc so it can be Sync.
    pub(crate) bootstrap_done: mpsc::UnboundedSender<()>,
}

impl TunnelScaffolding for AndroidScaffolding {
    fn protect(&self, socket: RawFd, _: &SocketAddr) -> io::Result<()> {
        debug!("AndroidScaffolding::protect() for fd {}", socket);
        let mobile = OnionmasqMobile::get();

        match mobile.call_jni_class_method::<jboolean>("protect", "(I)Z", &[JValue::Int(socket)]) {
            Ok(1) => {
                // 1 == JNI_TRUE; i.e. successful call
            }
            Ok(_) => {
                // 0 (or other); i.e. failed call
                warn!("AndroidScaffolding::protect(): got error from Java side");
                return Err(io::Error::new(
                    ErrorKind::Other,
                    "JNI protect() returned error".to_string(),
                ));
            }
            Err(e) => {
                error!("AndroidScaffolding::protect(): FFI failed: {}", e);
                return Err(io::Error::new(ErrorKind::Other, e.to_string()));
            }
        }
        Ok(())
    }
    fn isolate(&self, src: IpEndpoint, dst: IpEndpoint, ip_proto: u8) -> io::Result<u64> {
        // NOTE: using trace level logging here to avoid exposing `src` and `dst` to logcat
        trace!("isolate(): calling getConnectionOwnerUid({ip_proto}, {src:?}, {dst:?})");
        let ret = get_connection_owner_uid(
            ip_proto as i32,
            src.addr.into(),
            src.port.into(),
            dst.addr.into(),
            dst.port.into(),
        );
        trace!("isolate(): got uid of {}", ret);
        match u64::try_from(ret) {
            Ok(v) => Ok(v),
            Err(_) => Err(io::Error::new(
                ErrorKind::Other,
                "failed to determine a connection's owner UID",
            )),
        }
    }
    fn on_bootstrapped(&self) {
        let _ = self.bootstrap_done.send(());
    }
}

pub fn get_connection_owner_uid(
    protocol: i32,
    source_address: IpAddr,
    source_port: i32,
    destination_address: IpAddr,
    destination_port: i32,
) -> i32 {
    // https://developer.android.com/reference/android/net/ConnectivityManager#getConnectionOwnerUid(int,%20java.net.InetSocketAddress,%20java.net.InetSocketAddress)
    #[cfg(target_os = "android")]
    if OnionmasqMobile::get().get_android_api().unwrap() < 29 {
        return get_connection_owner_from_procfs(
            protocol,
            SocketAddr::new(source_address, source_port as u16),
            SocketAddr::new(destination_address, destination_port as u16),
        )
        .unwrap_or(-1);
    }

    let mobile = OnionmasqMobile::get();
    let guard = mobile.get_jni_env().expect("failed to get JNI env");

    let source_ip_bytes = match source_address {
        IpAddr::V4(source_address) => source_address.octets().to_vec(),
        IpAddr::V6(source_address) => source_address.octets().to_vec(),
    };
    let destination_ip_bytes = match destination_address {
        IpAddr::V4(destination_address) => destination_address.octets().to_vec(),
        IpAddr::V6(destination_address) => destination_address.octets().to_vec(),
    };

    let source_address_jbyte_array = guard
        .byte_array_from_slice(source_ip_bytes.as_slice())
        .unwrap();
    let destination_address_jbyte_array = guard
        .byte_array_from_slice(destination_ip_bytes.as_slice())
        .unwrap();

    mobile
        .call_jni_class_method::<jint>(
            "getConnectionOwnerUid",
            "(I[BI[BI)I",
            &[
                JValue::from(protocol),
                JValue::from(source_address_jbyte_array),
                JValue::from(source_port),
                JValue::from(destination_address_jbyte_array),
                JValue::from(destination_port),
            ],
        )
        .expect("failed to call getConnectionOwnerUid")
}

#[cfg(target_os = "android")]
pub fn get_connection_owner_from_procfs(
    protocol: i32,
    source: SocketAddr,
    destination: SocketAddr,
) -> procfs::ProcResult<i32> {
    Ok(match protocol {
        6 => {
            let entries = if source.is_ipv4() {
                procfs::net::tcp()?
            } else {
                procfs::net::tcp6()?
            };
            entries
                .iter()
                .filter(|entry| {
                    entry.local_address == source && entry.remote_address == destination
                })
                .map(|entry| entry.uid as i32)
                .next()
                .unwrap_or(-1)
        }
        17 => {
            let entries = if source.is_ipv4() {
                procfs::net::udp()?
            } else {
                procfs::net::udp6()?
            };
            entries
                .iter()
                .filter(|entry| {
                    entry.local_address == source && entry.remote_address == destination
                })
                .map(|entry| entry.uid as i32)
                .next()
                .unwrap_or(-1)
        }
        _ => -1,
    })
}
