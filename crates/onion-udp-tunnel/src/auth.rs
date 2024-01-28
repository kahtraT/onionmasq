//! Additional TURN authentication support

use crate::error::UdpTunnelError;
use rand::Rng;
use std::time::Duration;

/// TURN authentication methods
#[derive(Clone, Debug, PartialEq)]
pub enum TurnAuth {
    StaticSecret(String),
}

impl TurnAuth {
    /// Generate a specific username and password
    pub(crate) fn generate_credentials(&self) -> Result<(String, String), UdpTunnelError> {
        match self {
            TurnAuth::StaticSecret(secret) => {
                // Static long-term secret, for --use-auth-secret in coturn.
                // This is called the "TURN REST API" style not because a REST
                // API is involved but because it's intended for implementing
                // a service that vends individual time-limited credentials.
                //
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
