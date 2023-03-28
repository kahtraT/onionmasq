//! Handling the JNI foreign-function interface.

use crate::{errors, panic_handling, OnionmasqMobile};
use jni::objects::{JClass, JObject, JString};
use jni::JNIEnv;
use tracing::{debug, error, info};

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
        let mobile = OnionmasqMobile::get();
        if let Err(e) = mobile.run_proxy(env, cache_dir, data_dir, fd, exit_pointer) {
            error!("runProxy() returned error: {e:?}");
            errors::throw_java_exception_for(env, e).unwrap();
        }
    })
}

#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_closeProxy(
    env: JNIEnv,
    _: JClass,
    exit_pointer: JObject,
) {
    panic_handling::capture_unwind!(env, {
        let mobile = OnionmasqMobile::get();
        if let Err(e) = mobile.stop_proxy(env, exit_pointer) {
            error!("closeProxy() returned error: {e:?}");
            errors::throw_java_exception_for(env, e).unwrap();
        }
    })
}

#[no_mangle]
pub extern "C" fn Java_org_torproject_onionmasq_OnionMasqJni_init(env: JNIEnv, _: JClass) {
    panic_handling::capture_unwind!(env, {
        if let Err(e) = OnionmasqMobile::new(env) {
            error!("init() returned error: {e:?}");
            errors::throw_java_exception_for(env, e).unwrap();
        }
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
