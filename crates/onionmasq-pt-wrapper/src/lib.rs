//! Wraps Pluggable Transports written in Go, allowing Rust code to embed them directly and start
//! them without having to call `exec()`.

use log::{error, log};
use std::ffi::{c_char, CStr, CString};
use std::fmt::{self, Display};
use std::net::SocketAddr;
use std::sync::Once;

mod sys;

static INIT: Once = Once::new();

unsafe extern "C" fn go_logging_callback(log_level: u8, message: *const c_char) {
    let message = unsafe { CStr::from_ptr(message) };
    // These are the same as those in src-go/logging.go
    let level = match log_level {
        1 => log::Level::Debug,
        2 => log::Level::Info,
        3 => log::Level::Warn,
        4 => log::Level::Error,
        x => {
            error!("unknown log level {x} from Go code");
            log::Level::Error
        }
    };
    log!(level, "{}", message.to_string_lossy());
}

/// Initialise the library, setting up logging and registering pluggable transports in the Go
/// registry.
///
/// This function should be called before calling any other functions in this library. If you
/// do not, it will be called for you, and the code will panic if its return value is `Err`.
pub fn init() -> Result<(), String> {
    let mut ret = Ok(());
    INIT.call_once(|| unsafe {
        sys::SetLoggingCallback(Some(go_logging_callback));
        ret = handle_go_error(sys::InitialiseTransports());
    });
    ret
}

/// Handle a returned Go error (a nullable pointer to a C string).
fn handle_go_error(ret: *mut c_char) -> Result<(), String> {
    if ret.is_null() {
        Ok(())
    } else {
        // FIXME(eta): This leaks the string. Freeing it seems complicated and probably requires
        //             calling `libc::free` somehow.
        let cstr = unsafe { CStr::from_ptr(ret) };
        Err(cstr.to_string_lossy().to_string())
    }
}

/// A kind of pluggable transport supported by the library.
pub enum TransportKind {
    MeekLite,
    Obfs2,
    Obfs3,
    Obfs4,
    ScrambleSuit,
}

impl Display for TransportKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportKind::MeekLite => write!(f, "meek_lite"),
            TransportKind::Obfs2 => write!(f, "obfs2"),
            TransportKind::Obfs3 => write!(f, "obfs3"),
            TransportKind::Obfs4 => write!(f, "obfs4"),
            TransportKind::ScrambleSuit => write!(f, "scramblesuit"),
        }
    }
}

/// Start a copy of the transport `kind`, listening on the provided `socks_addr` for incoming SOCKS
/// connections, and storing necessary state in the `state_dir`.
///
/// Returns immediately. The transport runs in a goroutine.
pub fn start_transport(
    kind: TransportKind,
    socks_addr: SocketAddr,
    state_dir: &str,
) -> Result<(), String> {
    init().expect("onionmasq_pt_wrapper::init() failed");

    let transport_name =
        CString::new(kind.to_string()).expect("transport name somehow contained null");
    let socks_addr =
        CString::new(socks_addr.to_string()).expect("socks addr somehow contained null");
    let state_dir =
        CString::new(state_dir).map_err(|_| "state_dir contains a NUL byte".to_string())?;

    handle_go_error(unsafe {
        sys::StartTransport(
            transport_name.as_ptr() as *mut c_char,
            socks_addr.as_ptr() as *mut c_char,
            state_dir.as_ptr() as *mut c_char,
        )
    })?;

    Ok(())
}

#[cfg(test)]
mod test {
    use std::ffi::{c_char, CStr};
    use std::sync::Mutex;

    #[test]
    fn ffi_sanity_check() {
        assert_eq!(unsafe { crate::sys::SanityCheck() }, 42);
    }

    #[test]
    fn logging_test() {
        static RESULTS: Mutex<Option<(u8, String)>> = Mutex::new(None);

        extern "C" fn logging_callback(log_level: u8, message: *const c_char) {
            let message = unsafe { CStr::from_ptr(message) };
            *RESULTS.lock().unwrap() = Some((log_level, message.to_string_lossy().to_string()));
        }

        unsafe {
            crate::sys::LoggingTest(Some(logging_callback));
            assert_eq!(
                RESULTS.lock().unwrap().take(),
                Some((42, "example: lol".into()))
            );
        }
    }
}
