//! The `onionmasq-mobile` crate provides the Rust side of the Java `OnionMasqJni` class, allowing
//! Android applications to access the functionality provided by the Rust `onion-tunnel` crate.

mod errors;
mod ffi;
mod ffi_event;
mod panic_handling;
mod scaffolding;

use crate::scaffolding::AndroidScaffolding;
use anyhow::{Context, Result};
use arti_client::status::BootstrapStatus;
use ffi_event::BootstrapEvent;
use futures::StreamExt;
use jni::objects::{GlobalRef, JString};
use jni::objects::{JObject, JValue};
use jni::{AttachGuard, JNIEnv, JavaVM};
use once_cell::sync::OnceCell;
use onion_tunnel::OnionTunnel;
use std::sync::Mutex;
use tokio::runtime::Runtime;
use tokio::sync::broadcast;
use tracing::{debug, error, info};
use tracing_subscriber::fmt::Subscriber;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

static ONIONMASQ_MOBILE_SINGLETON: OnceCell<OnionmasqMobile> = OnceCell::new();
const HOLDER_FIELD_NAME: &str = "exitPointer";

/// A wrapper to run and control `onion-tunnel` from Android.
///
/// This `struct` is the main entrypoint for FFI interactions to and from the Android JNI interface.
/// It is initialised once from Java, and other JNI native methods are translated to calls on a
/// singleton instance of this `struct`.
pub struct OnionmasqMobile {
    /// A handle to the Java VM.
    jvm: JavaVM,
    /// A tokio Runtime.
    rt: Runtime,
    /// A reference to the `org.torproject.onionmasq.OnionMasqJni` Java class.
    class_ref: GlobalRef,
    /// If present, a path we should configure the proxy to log pcap files to.
    pcap_path: Mutex<Option<String>>,
}

impl OnionmasqMobile {
    /// Initialise the FFI layer, creating a singleton `OnionmasqMobile` object and returning it.
    /// This should be called only once at the start of the program before doing anything else.
    ///
    /// # Panics
    ///
    /// Panics if called twice, unless the previous invocations failed with `Err`.
    pub fn new(env: JNIEnv) -> Result<&'static Self> {
        panic_handling::register_panic_hook();

        if ONIONMASQ_MOBILE_SINGLETON.get().is_some() {
            panic!("OnionmasqMobile::new() called twice!");
        }

        // Set up logging via `tracing_android`:
        Subscriber::builder()
            .with_env_filter("info,onionmasq_mobile=debug,onion_tunnel=trace,arti_client=debug,tor_chanmgr=debug,tor_proto=debug,smoltcp=debug")
            .finish()
            .with(tracing_android::layer("onionmasq").unwrap())
            .init();

        info!("Hello from Rust!");

        // Make a tokio runtime.
        let rt = Runtime::new().context("couldn't create Tokio runtime")?;

        // `JNIEnv` cannot be sent across thread boundaries. To be able to use JNI
        // functions in other threads, we must first obtain the `JavaVM` interface
        // which, unlike `JNIEnv` is `Send`.
        let jvm = env.get_java_vm().context("couldn't get JavaVM")?;

        // We need to find the `OnionMasqJni` class, since we'll use some of its methods like
        // `protect()` in other code.
        debug!("Getting reference to \"org.torproject.onionmasq.OnionMasqJni\" class...");
        let class = env
            .find_class("org/torproject/onionmasq/OnionMasqJni")
            .context("failed to find OnionMasqJni class")?;

        let reference = env
            .new_global_ref(class)
            .context("failed to make global ref")?;

        let ret = Self {
            jvm,
            rt,
            class_ref: reference,
            pcap_path: Mutex::new(None),
        };
        if ONIONMASQ_MOBILE_SINGLETON.set(ret).is_err() {
            panic!("OnionmasqMobile::new() called concurrently somehow!");
        }
        Ok(Self::get())
    }

    /// Get the singleton `OnionmasqMobile` instance, assuming one is present.
    ///
    /// # Panics
    ///
    /// Panics if `init()` has not successfully been called yet.
    pub fn get() -> &'static Self {
        ONIONMASQ_MOBILE_SINGLETON
            .get()
            .expect("OnionmasqMobile::get() called without being initialised (did you forget to call init?)")
    }

    /// Get the Android API version.
    pub fn get_android_api(&self) -> Result<i32> {
        self.call_jni_class_method("getAndroidAPI", "()I", &[])
    }

    /// Run the `onion-tunnel` proxy.
    pub fn run_proxy(
        &self,
        env: JNIEnv,
        cache_dir: JString,
        data_dir: JString,
        fd: i32,
        exit_pointer: JObject,
    ) -> Result<()> {
        let cache_dir = env
            .get_string(cache_dir)
            .context("failed to get string cache_dir")?;
        let cache_dir = cache_dir.to_string_lossy();
        let data_dir = env
            .get_string(data_dir)
            .context("failed to get string for data_dir")?;
        let data_dir = data_dir.to_string_lossy();

        let api_version = self.get_android_api()?;
        debug!("Onionmasq_runProxy on Android API {}", api_version);

        let (android_exit_sender, android_exit_receiver) = broadcast::channel(2);
        let mut event_loop_exit_receiver = android_exit_sender.subscribe();

        env.set_rust_field(exit_pointer, HOLDER_FIELD_NAME, android_exit_sender)
            .context("error storing java exit pointer")?;

        let pcap_path = self.pcap_path.lock().unwrap().clone();

        let config = onion_tunnel::TorClientConfigBuilder::from_directories(
            format!("{data_dir}/arti-data"),
            format!("{cache_dir}/arti-cache"),
        )
        .build()
        .context("failed to make a TorClientConfig")?;

        self.rt.block_on(async move {
            debug!("creating onion_tunnel...");

            let mut onion_tunnel =
                OnionTunnel::create_with_fd(AndroidScaffolding, fd, config, pcap_path)
                    .await
                    .context("couldn't start onionmasq proxy")?;
            debug!("successfully created tun interface");

            let mut events = onion_tunnel.get_bootstrap_events();
            tokio::spawn(async move {
                debug!("starting bootstrap event listening ...");
                loop {
                    tokio::select! {
                        Some(bootstrap_status) = events.next() => {
                            let mobile = OnionmasqMobile::get();
                            if let Err(e) = mobile.on_bootstrap_status(bootstrap_status) {
                                error!("Failed to update bootstrap status: {e}");
                            }
                        },
                        _ = event_loop_exit_receiver.recv() => {
                            debug!("stopped event listener...");
                            break;
                        }
                    }
                }
            });

            debug!("starting onionmasq...");
            if let Err(e) = onion_tunnel
                .start_with_receiver(Some(android_exit_receiver))
                .await
            {
                error!("onion-tunnel failed: {e}");
                return Err(e.into());
            }
            debug!("stopped onionmasq...");
            Ok::<(), anyhow::Error>(())
        })?;
        Ok(())
    }

    fn stop_proxy(&self, env: JNIEnv, exit_pointer: JObject) -> Result<()> {
        debug!("closing proxy...");

        // Get the sender from the Java side.
        let sender = env
            .take_rust_field::<JObject, &str, tokio::sync::broadcast::Sender<i32>>(
                exit_pointer,
                crate::HOLDER_FIELD_NAME,
            )
            .context("take_rust_field failed for exit pointer")?;

        // If the send fails, that just means the other side is gone already.
        let _ = sender.send(1);
        Ok(())
    }

    /// Called as a callback when we have new bootstrap status information.
    fn on_bootstrap_status(&self, status: BootstrapStatus) -> Result<()> {
        let bootstrap_event = BootstrapEvent::new(status);
        let serialized_bootstrap_status = serde_json::to_string(&bootstrap_event)
            .context("failed to serialize bootstrap status")?;

        let local_env = self
            .jvm
            .attach_current_thread()
            .context("failed to attach current thread")?;

        let jstring = local_env
            .new_string(serialized_bootstrap_status)
            .context("JString creation failed")?;

        self.call_jni_class_method::<()>(
            "updateProgress",
            "(Ljava/lang/String;)V",
            &[JValue::from(jstring)],
        )
        .context("updateProgress call failed")?;
        Ok(())
    }

    /// Set a path that the tunnel should log `.pcap` files of all traffic to.
    ///
    /// This only takes effect when starting the tunnel afresh.
    pub fn set_pcap_path(&self, path: Option<String>) {
        *self.pcap_path.lock().unwrap() = path;
    }

    /// Get a JNI environment by attaching the current thread to the JVM, if it isn't
    /// already attached.
    pub fn get_jni_env(&self) -> Result<AttachGuard> {
        let guard = self
            .jvm
            .attach_current_thread()
            .context("failed to attach current thread")?;
        Ok(guard)
    }

    /// Call a method on the `org.torproject.onionmasq.OnionMasqJni` class, and try to convert the
    /// returned Java type into the Rust type `T`.
    //
    // TODO(eta): I'm pretty sure the lifetimes here are slightly unsound.
    pub fn call_jni_class_method<T>(
        &self,
        method: &str,
        signature: &str,
        args: &[JValue],
    ) -> Result<T>
    where
        T: for<'a> TryFrom<JValue<'a>, Error = jni::errors::Error>,
    {
        let guard = self.get_jni_env()?;
        let result = guard
            .call_static_method(&self.class_ref, method, signature, args)
            .with_context(|| format!("calling method {method} on OnionMasqJni failed"))?;
        let ret = result.try_into().with_context(|| {
            // Include the type name to help figure out what went wrong.
            format!(
                "failed to convert return value of {method} on OnionMasqJni to {}",
                std::any::type_name::<T>()
            )
        })?;
        Ok(ret)
    }
}
