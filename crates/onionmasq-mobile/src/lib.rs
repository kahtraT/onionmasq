#![allow(non_snake_case)]

#[cfg(target_os = "android")]
use android_logger::Config;
#[cfg(target_os = "android")]
use jni::objects::{JClass, JString};
#[cfg(target_os = "android")]
use jni::JNIEnv;
use log::debug;
use log::Level;
use onion_tunnel::OnionTunnel;

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_org_torproject_OnionMasq_runProxy(
    env: JNIEnv,
    _: JClass,
    fd: i32,
    interface_name: JString,
    cache_dir: JString,
    data_dir: JString,
) {
    debug!("Onionmasq_runProxy");
    let rt = tokio::runtime::Runtime::new().expect("failed to create tokio runtime");
    let cache_dir = env.get_string(cache_dir).expect("cache_dir is invalid");
    let cache_dir = cache_dir.to_string_lossy();
    let data_dir = env.get_string(data_dir).expect("data_dir is invalid");
    let data_dir = data_dir.to_string_lossy();
    // TODO arti data should probably be put in the datadir, not the cachedir
    let config = onion_tunnel::TorClientConfigBuilder::from_directories(
        format!("{}/arti-data", data_dir),
        format!("{}/arti-cache", cache_dir),
    )
    .build()
    .unwrap();
    rt.block_on(async move {
        debug!("creating onion_tunnel...");

        let mut onion_tunnel: OnionTunnel;
        match OnionTunnel::create_with_fd(
            &env.get_string(interface_name)
                .expect("interface_name is invalid")
                .to_string_lossy(),
            fd,
            config,
        )
        .await
        {
            Ok(v) => {
                debug!("successfully created tun interface");
                onion_tunnel = v;
            }
            Err(e) => {
                debug!("couldn't start onionmasq proxy ({})", e);
                return;
            }
        }
        debug!("starting onionmasq...");
        _ = onion_tunnel.start().await;
        debug!("stopped onionmasq...");
    });
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn Java_org_torproject_OnionMasq_initLogging(_env: JNIEnv, _: JClass) {
    android_logger::init_once(
        Config::default()
            .with_min_level(Level::Trace)
            .with_tag("onionmasq"),
    );
    debug!("logger initialized");
}
