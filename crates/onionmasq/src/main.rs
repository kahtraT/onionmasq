use anyhow::Context;
use clap::{Arg, ArgMatches, Command};
use log::{info, warn};
use onion_tunnel::config::{TunnelConfig, TurnAuth, TurnConfig};
#[cfg(target_os = "linux")]
use onion_tunnel::scaffolding::LinuxScaffolding;
use onion_tunnel::scaffolding::UdpTunnelChoice;
use onion_tunnel::{CountryCode, OnionTunnel};
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use tracing_subscriber::FmtSubscriber;

/// Obtain the TURN shared secret in the following fashion:
/// 1. If given, read the file at `turn-secret-file`
/// 2. If given, use `turn-secret`
/// 3. Return [`TurnAuth::None`]
fn get_turn_secret(matches: &ArgMatches) -> anyhow::Result<TurnAuth> {
    if let Some(turn_secret_path) = matches.get_one::<String>("turn-secret-file") {
        // TODO: Consider checking the permissions of `turn_secret_path`,
        // although this might increase the complexity and portability of the
        // code in a non-justified fashion.
        let secret = fs::read_to_string(turn_secret_path)?
            .to_string()
            .trim()
            .to_string();
        Ok(TurnAuth::Secret(secret))
    } else if let Some(turn_secret) = matches.get_one::<String>("turn-secret") {
        Ok(TurnAuth::Secret(turn_secret.clone()))
    } else {
        Ok(TurnAuth::None)
    }
}

const ENV_FILTER_VERBOSE: &str =
    "info,smoltcp=trace,onion_tunnel=trace,arti_client=debug,tor_chanmgr=debug,tor_proto=debug";
const ENV_FILTER_TAME: &str = "info";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let matches = Command::new("onionmasq")
        .version(env!("CARGO_PKG_VERSION"))
        .author("eta <eta@torproject.org>")
        .about("A magical TUN device that feeds traffic via Tor.")
        .arg(
            Arg::new("arti-config")
            .short('a')
            .long("arti-config")
            .value_name("PATH")
            .help("Path to a manual arti.toml configuration")
        )
        .arg(
            Arg::new("disable-fs-permission-checks")
            .long("disable-fs-permission-checks")
            .help("Don't check permissions on the files we use")
            .action(clap::ArgAction::SetTrue),
        )
        .arg(
            Arg::new("tun-device")
                .short('d')
                .long("device")
                .value_name("DEVICE")
                .default_value("onion0")
                .help(
                    "Name of a TUN device to use. Will attempt to create one if it doesn't exist.",
                ),
        )
        .arg(
            Arg::new("country-code")
                .short('c')
                .long("country-code")
                .value_name("DE|NL|etc")
                .help("Make traffic come from exit nodes in this country (ISO 3166-1 alpha-2 country code)"),
        )
        /* TODO(eta): make this a thing
        .arg(Arg::new("whole-system")
            .short('s')
            .long("whole-system")
            .help("Make all system traffic go through the onionmasq TUN device. Off by default.")
            .action(clap::ArgAction::SetTrue)
        )
         */
        .arg(
            Arg::new("turn-server")
            .long("turn-server")
            .value_name("HOST:PORT")
            .help("TURN relay server to contact through Tor, for tunneling UDP traffic")
        )
        .arg(
            Arg::new("turn-secret")
            .long("turn-secret")
            .value_name("STRING")
            .help("Shared secret for TURN server authorization")
        )
        .arg(
            Arg::new("turn-secret-file")
            .long("turn-secret-file")
            .value_name("PATH")
            .help("Path to a file containing the shared secret for TURN server authorization")
        )
        .arg(Arg::new("debug")
            .long("debug")
            .help("Enable detailed debug logging. Off by default.")
            .action(clap::ArgAction::SetTrue)
        )
        .arg(Arg::new("verbose")
            .short('v')
            .long("verbose")
            .help("Print information about successful and failed connections. Off by default.")
            .action(clap::ArgAction::SetTrue))
        .get_matches();

    let mut onion_cfg: TunnelConfig = Default::default();
    onion_cfg.arti_cfg_path = matches
        .get_one::<String>("arti-config")
        .map(|p| PathBuf::from_str(p).expect("invalid path supplied"));

    onion_cfg.disable_fs_permission_checks = matches.get_flag("disable-fs-permission-checks");

    let filter = if matches.get_flag("debug") {
        ENV_FILTER_VERBOSE
    } else {
        ENV_FILTER_TAME
    };

    let log_connections = matches.get_flag("verbose");

    let country_code = matches
        .get_one("country-code")
        .map(|x: &String| CountryCode::from_str(x))
        .transpose()
        .context("invalid country code provided")?;

    let tun_device: &String = matches.get_one("tun-device").unwrap();

    // We obtain this information regardless of the presence of a turn-server,
    // because we always want to inform about security warnings related to the
    // `turn-secret` option.
    let turn_auth = get_turn_secret(&matches)?;

    let udp_config = match matches.get_one::<String>("turn-server") {
        None => Default::default(),
        Some(server) => {
            let mut config =
                TurnConfig::new(server).context("TURN server isn't a valid Tor address")?;
            config.auth = turn_auth;
            UdpTunnelChoice::Turn(Arc::new(config))
        }
    };

    FmtSubscriber::builder().with_env_filter(filter).init();

    info!(
        "Starting onionmasq {} on device '{}'...",
        env!("CARGO_PKG_VERSION"),
        tun_device
    );

    // Warn if `turn-secret was supplied`
    if matches.get_one::<String>("turn-secret").is_some() {
        warn!("Providing --turn-secret opens a security vulnerability, consider using --turn-secret-file exclusively");
    }

    // Check whether we can call setsockopt(). If we can't, don't bother doing so in future, since
    // we probably don't have the capabilities; just print an explanatory warning instead.

    #[cfg(target_os = "linux")]
    let can_mark = LinuxScaffolding::can_mark();
    #[cfg(not(target_os = "linux"))]
    let can_mark = false;

    #[cfg(target_os = "linux")]
    {
        if can_mark {
            info!(
                "Outgoing connections (to the Tor network) will use fwmark {:#x}.",
                LinuxScaffolding::FWMARK
            );
        } else {
            warn!("Calling setsockopt() failed");
            warn!("Setting fwmarks on outgoing sockets will be disabled.");
            warn!("Make the onionmasq binary CAP_NET_ADMIN to fix this problem.");
        }

        let scaffolding = LinuxScaffolding {
            can_mark,
            cc: country_code,
            log_connections,
            udp_config,
        };

        let mut onion_tunnel = OnionTunnel::new(scaffolding, "onion0", onion_cfg).await?;

        info!("Connecting to Tor...");

        #[cfg(target_os = "linux")]
        tokio::select! {
            _ = onion_tunnel.run() => (),
            _ = tokio::signal::ctrl_c() => {
                info!("Received ^C; stopping tunnel.");
            }
        };
    }

    Ok(())
}
