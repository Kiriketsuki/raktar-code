use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use raktar_launch::{LaunchInput, LaunchMessage};

use crate::logging;
use crate::runtime::RuntimeState;
use crate::state_home;

use super::UNKNOWN_IDENTITY;

const DEFAULT_BIND_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartKind {
    AppLaunched,
    Manual,
}

impl StartKind {
    pub(super) fn emits_readiness(self) -> bool {
        matches!(self, Self::AppLaunched)
    }
}

pub(super) struct ServerConfig {
    pub(super) home_path: PathBuf,
    pub(super) bind_host: IpAddr,
    pub(super) port: u16,
    pub(super) launch: StartKind,
}

impl ServerConfig {
    pub(super) fn from_input(input: LaunchInput) -> (Self, RuntimeState) {
        match input {
            LaunchInput::Message(LaunchMessage {
                home_path,
                bind_host,
                port,
                startup_secret,
                ..
            }) => (
                Self {
                    home_path,
                    bind_host,
                    port,
                    launch: StartKind::AppLaunched,
                },
                RuntimeState::new(startup_secret),
            ),
            LaunchInput::Missing => (
                Self {
                    home_path: state_home::default_state_home(),
                    bind_host: DEFAULT_BIND_HOST,
                    port: DEFAULT_PORT,
                    launch: StartKind::Manual,
                },
                RuntimeState::without_startup_secret(),
            ),
        }
    }
}

pub(super) fn log_launch_input(config: &ServerConfig) {
    if config.launch == StartKind::AppLaunched {
        logging::info_event(
            UNKNOWN_IDENTITY,
            "launch_received",
            "local launch message accepted",
        );
    } else {
        logging::warn_event(
            UNKNOWN_IDENTITY,
            "launch_missing",
            "local launch stream missing, using defaults without readiness report",
        );
    }
}
