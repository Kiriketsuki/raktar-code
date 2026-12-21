use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use raktar_launch::{LaunchError, LaunchMessage};

use crate::port_scan::{MIN_PORT, PortScanError, choose_loopback_port};
use crate::server_binary::{ServerBinaryError, find_server_binary};
use crate::server_process::ActiveChild;
use crate::startup_secret::{ClockError, SecretError, StartupSecret, current_window_number};
use crate::supervision::{Supervision, SupervisionEffect, SupervisionEvent, SupervisionState};

/// Bind host of the Slice 1 local server launch.
pub const LOOPBACK_BIND_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Inputs for one local server launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherConfig {
    pub home_path: PathBuf,
    pub bind_host: IpAddr,
    pub configured_port: Option<u16>,
}

impl LauncherConfig {
    pub fn new(home_path: PathBuf) -> Self {
        Self {
            home_path,
            bind_host: LOOPBACK_BIND_HOST,
            configured_port: None,
        }
    }
}

/// Error value from the desktop shell launch path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherError {
    Secret(SecretError),
    ServerBinary(ServerBinaryError),
    Port(PortScanError),
    NonLoopbackBindHost,
    EmptyHomePath,
    InvalidState,
    Clock(ClockError),
    Token,
    Launch(LaunchError),
    SpawnFailed(std::io::ErrorKind),
    ChildPipeMissing,
    ThreadFailed(std::io::ErrorKind),
    WaitFailed(std::io::ErrorKind),
    KillFailed(std::io::ErrorKind),
    ReapTimeout,
    Stop(raktar_launch::StopError),
}

impl LauncherError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Secret(error) => error.tag(),
            Self::ServerBinary(error) => error.tag(),
            Self::Port(error) => error.tag(),
            Self::NonLoopbackBindHost => "non-loopback-bind-host",
            Self::EmptyHomePath => "empty-home-path",
            Self::InvalidState => "invalid-launcher-state",
            Self::Clock(error) => error.tag(),
            Self::Token => "startup-token-failed",
            Self::Launch(error) => error.tag(),
            Self::SpawnFailed(_) => "server-spawn-failed",
            Self::ChildPipeMissing => "server-pipe-missing",
            Self::ThreadFailed(_) => "reader-thread-failed",
            Self::WaitFailed(_) => "server-wait-failed",
            Self::KillFailed(_) => "server-kill-failed",
            Self::ReapTimeout => "server-reap-timeout",
            Self::Stop(error) => error.tag(),
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Secret(error) => error.message(),
            Self::ServerBinary(error) => error.message(),
            Self::Port(error) => error.message(),
            Self::NonLoopbackBindHost => "the local launch bind host must be loopback",
            Self::EmptyHomePath => "the state home path is empty",
            Self::InvalidState => "the launcher cannot start in its current state",
            Self::Clock(error) => error.message(),
            Self::Token => "could not derive the startup token",
            Self::Launch(error) => error.message(),
            Self::SpawnFailed(_) => "could not start the local server process",
            Self::ChildPipeMissing => "the local server process has no private stream",
            Self::ThreadFailed(_) => "could not start a server stream reader",
            Self::WaitFailed(_) => "could not wait for the local server process",
            Self::KillFailed(_) => "could not kill the local server process",
            Self::ReapTimeout => "the local server process did not exit after the kill",
            Self::Stop(error) => error.message(),
        }
    }
}

/// Desktop shell runner for one app run. One startup secret feeds each start.
pub struct LocalServerLauncher {
    config: LauncherConfig,
    binary: PathBuf,
    secret: StartupSecret,
    supervision: Supervision,
    child: Option<ActiveChild>,
    selected_port: Option<u16>,
    protocol_version: Option<u32>,
}

impl LocalServerLauncher {
    pub fn new(config: LauncherConfig) -> Result<Self, LauncherError> {
        let binary = find_server_binary().map_err(LauncherError::ServerBinary)?;
        Self::with_binary(config, binary)
    }

    pub fn with_binary(config: LauncherConfig, binary: PathBuf) -> Result<Self, LauncherError> {
        if !config.bind_host.is_loopback() {
            return Err(LauncherError::NonLoopbackBindHost);
        }
        if config.home_path.as_os_str().is_empty() {
            return Err(LauncherError::EmptyHomePath);
        }
        if matches!(config.configured_port, Some(port) if port < MIN_PORT) {
            return Err(LauncherError::Port(PortScanError::InvalidPort));
        }
        let secret = StartupSecret::generate().map_err(LauncherError::Secret)?;
        Ok(Self {
            config,
            binary,
            secret,
            supervision: Supervision::idle(),
            child: None,
            selected_port: None,
            protocol_version: None,
        })
    }

    pub fn state(&self) -> &SupervisionState {
        self.supervision.state()
    }

    pub fn selected_port(&self) -> Option<u16> {
        self.selected_port
    }

    pub fn protocol_version(&self) -> Option<u32> {
        self.protocol_version
    }

    pub fn start(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        if !matches!(self.supervision.state(), SupervisionState::Idle) {
            return Err(LauncherError::InvalidState);
        }
        let outcome = self.supervision.apply(now, SupervisionEvent::Start);
        self.supervision = outcome.supervision;
        if outcome.effects.contains(&SupervisionEffect::LaunchServer)
            && let Err(error) = self.launch_child()
        {
            self.abort_to_idle();
            return Err(error);
        }
        Ok(outcome.effects)
    }

    pub fn step(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        let mut events = Vec::new();
        let mut exited = false;
        if let Some(active) = self.child.as_mut() {
            if let Some(result) = active.take_readiness() {
                match result {
                    Ok(report) => {
                        self.protocol_version = Some(report.protocol_version);
                        events.push(SupervisionEvent::ReadinessReported);
                    }
                    Err(_readiness_error) => {
                        // A malformed or closed report stream settles through exit or timeout.
                    }
                }
            }
            if active.take_migration_progress() {
                events.push(SupervisionEvent::MigrationProgress);
            }
            match active.try_exit() {
                Ok(Some(exit)) => {
                    exited = true;
                    events.push(SupervisionEvent::ChildExited(exit));
                }
                Ok(None) => {}
                Err(kind) => return Err(LauncherError::WaitFailed(kind)),
            }
        }
        if exited {
            self.child = None;
            self.selected_port = None;
            self.protocol_version = None;
        }
        let mut effects = Vec::new();
        for event in events {
            let outcome = self.supervision.apply(now, event);
            self.supervision = outcome.supervision;
            effects.extend(outcome.effects);
        }
        let ticked = self.supervision.apply(now, SupervisionEvent::Tick);
        self.supervision = ticked.supervision;
        effects.extend(ticked.effects);
        if effects.contains(&SupervisionEffect::LaunchServer)
            && let Err(error) = self.launch_child()
        {
            self.abort_to_idle();
            return Err(error);
        }
        Ok(effects)
    }

    pub fn quit(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        let outcome = self.supervision.apply(now, SupervisionEvent::Quit);
        self.supervision = outcome.supervision;
        self.selected_port = None;
        self.protocol_version = None;
        let needs_stop = outcome
            .effects
            .iter()
            .any(|effect| matches!(effect, SupervisionEffect::StopServer { .. }));
        if let Some(active) = self.child.take() {
            if needs_stop {
                active.shutdown()?;
            } else {
                // Defensive cleanup; no child belongs to a state without stop.
                drop(active);
            }
        }
        Ok(outcome.effects)
    }

    fn launch_child(&mut self) -> Result<(), LauncherError> {
        let port =
            choose_loopback_port(self.config.configured_port).map_err(LauncherError::Port)?;
        let window = current_window_number(SystemTime::now()).map_err(LauncherError::Clock)?;
        let token = self
            .secret
            .startup_token(window)
            .map_err(|_| LauncherError::Token)?;
        let message = LaunchMessage {
            home_path: self.config.home_path.clone(),
            bind_host: self.config.bind_host,
            port,
            startup_secret: self.secret.as_str().to_string(),
            startup_token: token,
        };
        let active = ActiveChild::spawn(&self.binary, &message)?;
        self.child = Some(active);
        self.selected_port = Some(port);
        self.protocol_version = None;
        Ok(())
    }

    fn abort_to_idle(&mut self) {
        self.supervision = Supervision::idle();
        self.child = None;
        self.selected_port = None;
        self.protocol_version = None;
    }
}
