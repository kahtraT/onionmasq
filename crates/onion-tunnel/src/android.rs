#![allow(non_snake_case)]
extern crate android_logger;

mod lib

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use log::Level;
use android_logger::Config;

#[no_mangle]
pub extern "C" fn Java_org_tor_OnionMasq_runProxy(
    env: JNIEnv,
    _: JClass,
    fd: i32,
    interface_name: JString
    cache_dir: JString,
) -> jstring {
    let mut onion_tunnel = OnionTunnel::new(interface_name, fd: fd).await; //OnionTunnel::new("onion0").await;

    tokio::select! {
        r = onion_tunnel.start() => match r {
            Ok() =>  info!("stopped proxy");
            Err(e) => format!("Error: {}", e) 
        }
    };

    Ok(())
}


/// Android 5.0 to 6.0 misses this function, which prevent Arti from running. This is a translation
/// to Rust of Musl implementation. If you don't plan to support anything below Android 7.0, you
/// should probably not copy this code.
/// It might be possible to support Android 4.4 and below with the same trick applied to more
/// functions (at least create_epoll1), but this might not be worth the effort.
#[no_mangle]
pub unsafe extern "C" fn lockf(fd: libc::c_int, cmd: libc::c_int, len: libc::off_t) -> libc::c_int {
    use libc::*;
    let mut l = flock {
        l_type: F_WRLCK as i16,
        l_whence: SEEK_CUR as i16,
        l_len: len,
        l_pid: 0,
        l_start: 0,
    };
    match cmd {
        F_TEST => {
            l.l_type = F_RDLCK as i16;
            if fcntl(fd, F_GETLK, &l) < 0 {
                return -1;
            }
            if l.l_type == F_UNLCK as i16 || l.l_pid == getpid() {
                return 0;
            }
            *__errno() = EACCES;
            -1
        }
        F_ULOCK => {
            l.l_type = F_UNLCK as i16;
            fcntl(fd, F_SETLK, &l)
        }
        F_TLOCK => fcntl(fd, F_SETLK, &l),
        F_LOCK => fcntl(fd, F_SETLKW, &l),
        _ => {
            *__errno() = EINVAL;
            -1
        }
    }
}
