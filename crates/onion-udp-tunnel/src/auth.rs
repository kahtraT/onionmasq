//! Additional TURN authentication support

use crate::error::UdpTunnelError;
use rand::Rng;
use std::time::Duration;

/// TURN authentication methods
#[derive(Clone, Debug, PartialEq)]
pub enum TurnAuth {
    /// No authentication supported
    ///
    /// If the server requires authentication, the allocation will fail.
    ///
    None,

    /// TURN Username and password
    ///
    /// The username will be sent in cleartext. Passwords are used to compute
    /// an "integrity" digest that's included with allocate, bind, and refresh
    /// messages.
    ///
    UsernamePassword(String, String),

    /// Static long-term secret, for `--use-auth-secret` in coturn
    ///
    /// This is also referred to as the "TURN REST API" style of auth, because
    /// it's intended for use cases where this secret is known to a trusted
    /// server but not to untrusted clients. The shared secret generates
    /// time-limited username/password pairs.
    ///
    StaticSecret(String),
}

impl TurnAuth {
    /// Generate a specific username and password
    pub(crate) fn generate_credentials(&self) -> Result<(String, String), UdpTunnelError> {
        match self {
            TurnAuth::None => Err(UdpTunnelError::AuthRequired),
            TurnAuth::UsernamePassword(username, password) => {
                Ok((username.to_owned(), password.to_owned()))
            }
            TurnAuth::StaticSecret(secret) => {
                // The timestamp is randomized somewhat, in order to avoid
                // leaking the client's precise timestamp if we don't need to.
                //
                // Typically this cannot fail; this propagates an error from
                // the underlying library, which only actually occurs if the
                // system clock is set earlier than the UNIX epoch.

                let mut rng = rand::thread_rng();
                let duration_range = (60 * 30)..(60 * 90);
                let duration = Duration::from_secs(rng.gen_range(duration_range));
                Ok(turn::auth::generate_long_term_credentials(
                    secret, duration,
                )?)
            }
        }
    }
}
