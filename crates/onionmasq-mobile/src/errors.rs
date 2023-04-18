//! Error handling, and communicating failures across the JNI boundary.

use jni::JNIEnv;
use onion_tunnel::errors::{ArtiError, ArtiErrorKind, HasKind};

/// Throws a Java exception corresponding to the provided error.
///
/// This will attempt to find an error type in the error's chain that corresponds to one of the
/// more specific Java exception types. If this fails, it'll just throw a generic
/// `OnionmasqException`.
pub fn throw_java_exception_for(env: JNIEnv, e: anyhow::Error) -> jni::errors::Result<()> {
    // Using the 'debug' formatter results in a complete list of error causes according to
    // the `anyhow` docs.
    let formatted = format!("{e:?}");

    for e in e.chain() {
        if e.is::<jni::errors::Error>() {
            // To be honest I suspect this kind of error wouldn't even get to this stage, but
            // whatever.
            return env.throw_new(
                "org/torproject/onionmasq/errors/JniMisuseException",
                formatted,
            );
        }
        if let Some(arti_e) = e.downcast_ref::<ArtiError>() {
            return match arti_e.kind() {
                ArtiErrorKind::CacheAccessFailed
                | ArtiErrorKind::CacheCorrupted
                | ArtiErrorKind::PersistentStateAccessFailed
                | ArtiErrorKind::PersistentStateCorrupted => env.throw_new(
                    "org/torproject/onionmasq/errors/ArtiStateException",
                    formatted,
                ),
                ArtiErrorKind::TorAccessFailed | ArtiErrorKind::LocalNetworkError => env.throw_new(
                    "org/torproject/onionmasq/errors/TorAccessException",
                    formatted,
                ),
                _ => env.throw_new("org/torproject/onionmasq/errors/ArtiException", formatted),
            };
        }
    }
    env.throw_new(
        "org/torproject/onionmasq/errors/OnionmasqException",
        formatted,
    )
}
