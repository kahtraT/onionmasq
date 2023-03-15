//! Handling the JNI foreign-function interface.

use crate::{panic_handling, OnionmasqMobile};
use jni::objects::{JClass, JObject, JString};
use jni::JNIEnv;
use tracing::{debug, info};

#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_runProxy(
    env: JNIEnv,
    _: JClass,
    fd: i32,
    cache_dir: JString,
    data_dir: JString,
    exit_pointer: JObject,
) {
    panic_handling::capture_unwind!(env, {
        let cache_dir = env
            .get_string(cache_dir)
            .expect("failed to get string cache_dir");
        let cache_dir = cache_dir.to_string_lossy();
        let data_dir = env
            .get_string(data_dir)
            .expect("failed to get string for data_dir");
        let data_dir = data_dir.to_string_lossy();
        let mobile = OnionmasqMobile::get();
        mobile
            .run_proxy(env, &cache_dir, &data_dir, fd, exit_pointer)
            .expect("OnionmasqMobile::run_proxy failed")
    })
}

#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_closeProxy(
    env: JNIEnv,
    _: JClass,
    exit_pointer: JObject,
) {
    panic_handling::capture_unwind!(env, {
        debug!("closing proxy...");

        // Retriving sender to trigger close
        match env.take_rust_field::<JObject, &str, tokio::sync::broadcast::Sender<i32>>(
            exit_pointer,
            crate::HOLDER_FIELD_NAME,
        ) {
            Ok(android_exit_sender) => match android_exit_sender.send(1) {
                Ok(_) => {
                    debug!("send exit OK");
                }
                Err(error) => {
                    debug!("send exit FAILED");
                    debug!("{:?}", error);
                }
            },
            Err(error) => debug!("take_rust_field error {:?}", error),
        }
    })
}
#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_init(env: JNIEnv, _: JClass) {
    panic_handling::capture_unwind!(env, {
        OnionmasqMobile::new(env).expect("failed to initialise OnionmasqMobile");
    })
}

#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_setPcapPath(
    env: JNIEnv,
    _: JClass,
    path: JString,
) {
    panic_handling::capture_unwind!(env, {
        debug!("setPcapPath()");
        let path = env.get_string(path).expect("path is invalid");
        let path = path.to_string_lossy();
        info!("enabling pcap logging to path: {}", path);
        let path = if path.is_empty() {
            None
        } else {
            Some(path.to_string())
        };
        OnionmasqMobile::get().set_pcap_path(path);
    })
}
