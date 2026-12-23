use std::ffi::OsString;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use raktar_launch::{
    HomeFolderError, LaunchError, LaunchMessage, ReadinessReport, home_folder, home_folder_from_env,
};

use crate::port_scan::{MIN_PORT, PortScanError, choose_loopback_port};
use crate::server_binary::{ServerBinaryError, find_server_binary};
use crate::server_process::{ActiveChild, ServerStreamEvent};
use crate::startup_secret::{ClockError, SecretError, StartupSecret, current_window_number};
use crate::supervision::{Supervision, SupervisionEffect, SupervisionEvent, SupervisionState};

/// Bind host of the Slice 1 local server launch.
pub const LOOPBACK_BIND_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// Migration progress report content carried through the launcher. Spec 01 B27.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationReport {
    Start,
    Step {
        step_number: u32,
        step_count: u32,
        long_step: bool,
    },
    Finish,
}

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
    HomeFolder(HomeFolderError),
    PathFailed(std::io::ErrorKind),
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
            Self::HomeFolder(error) => error.tag(),
            Self::PathFailed(_) => "path-absolute-failed",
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
            Self::HomeFolder(error) => error.message(),
            Self::PathFailed(_) => "could not make a launcher path absolute",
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
    working_folder: PathBuf,
    secret: StartupSecret,
    supervision: Supervision,
    child: Option<ActiveChild>,
    selected_port: Option<u16>,
    protocol_version: Option<u32>,
    readiness: Option<ReadinessReport>,
    local_address: Option<String>,
    migration_reports: Vec<MigrationReport>,
    process_ended: bool,
    readiness_seen: bool,
}

impl LocalServerLauncher {
    pub fn new(config: LauncherConfig) -> Result<Self, LauncherError> {
        let binary = find_server_binary().map_err(LauncherError::ServerBinary)?;
        Self::with_binary(config, binary)
    }

    pub fn with_binary(config: LauncherConfig, binary: PathBuf) -> Result<Self, LauncherError> {
        let working_folder = home_folder().map_err(LauncherError::HomeFolder)?;
        Self::with_binary_and_working_folder(config, binary, working_folder)
    }

    /// Create a launcher with the home folder from a supplied environment lookup.
    pub fn with_binary_and_env<F>(
        config: LauncherConfig,
        binary: PathBuf,
        env: F,
    ) -> Result<Self, LauncherError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let working_folder = home_folder_from_env(env).map_err(LauncherError::HomeFolder)?;
        Self::with_binary_and_working_folder(config, binary, working_folder)
    }

    fn with_binary_and_working_folder(
        config: LauncherConfig,
        binary: PathBuf,
        working_folder: PathBuf,
    ) -> Result<Self, LauncherError> {
        if !config.bind_host.is_loopback() {
            return Err(LauncherError::NonLoopbackBindHost);
        }
        if config.home_path.as_os_str().is_empty() {
            return Err(LauncherError::EmptyHomePath);
        }
        if matches!(config.configured_port, Some(port) if port < MIN_PORT) {
            return Err(LauncherError::Port(PortScanError::InvalidPort));
        }
        check_working_folder(&working_folder).map_err(LauncherError::HomeFolder)?;
        let home_path = absolute_path(&config.home_path)?;
        let binary = absolute_path(&binary)?;
        let secret = StartupSecret::generate().map_err(LauncherError::Secret)?;
        Ok(Self {
            config: LauncherConfig {
                home_path,
                ..config
            },
            binary,
            working_folder,
            secret,
            supervision: Supervision::idle(),
            child: None,
            selected_port: None,
            protocol_version: None,
            readiness: None,
            local_address: None,
            migration_reports: Vec::new(),
            process_ended: false,
            readiness_seen: false,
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

    /// Readiness report of the running server process.
    pub fn readiness_report(&self) -> Option<&ReadinessReport> {
        self.readiness.as_ref()
    }

    /// Whether a readiness report arrived in this app run.
    pub fn readiness_seen(&self) -> bool {
        self.readiness_seen
    }

    /// Loopback address of the running local server with its picked port.
    pub fn local_address(&self) -> Option<&str> {
        self.local_address.as_deref()
    }

    /// Startup secret of this app run for the client token source.
    pub fn startup_secret(&self) -> StartupSecret {
        self.secret.clone()
    }

    /// Take the migration reports received since the previous call.
    pub fn take_migration_reports(&mut self) -> Vec<MigrationReport> {
        std::mem::take(&mut self.migration_reports)
    }

    /// Take the signal that the server process ended since the previous call.
    pub fn take_process_ended(&mut self) -> bool {
        std::mem::take(&mut self.process_ended)
    }

    pub fn start(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        if !matches!(self.supervision.state(), SupervisionState::Idle) {
            return Err(LauncherError::InvalidState);
        }
        self.migration_reports.clear();
        self.process_ended = false;
        self.readiness_seen = false;
        let outcome = self.supervision.apply(now, SupervisionEvent::Start);
        self.supervision = outcome.supervision;
        self.launch_if_requested(&outcome.effects)?;
        Ok(outcome.effects)
    }

    pub fn step(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        let (events, exited) = self.poll_child()?;
        if exited {
            self.child = None;
            self.selected_port = None;
            self.protocol_version = None;
            self.readiness = None;
            self.local_address = None;
            self.migration_reports.clear();
            self.process_ended = true;
        }
        let mut effects = self.apply_events(now, events);
        let ticked = self.supervision.apply(now, SupervisionEvent::Tick);
        self.supervision = ticked.supervision;
        effects.extend(ticked.effects);
        self.launch_if_requested(&effects)?;
        Ok(effects)
    }

    pub fn quit(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, LauncherError> {
        let outcome = self.supervision.apply(now, SupervisionEvent::Quit);
        self.supervision = outcome.supervision;
        self.selected_port = None;
        self.protocol_version = None;
        self.readiness = None;
        self.local_address = None;
        self.migration_reports.clear();
        let stop_timeout = outcome.effects.iter().find_map(|effect| match effect {
            SupervisionEffect::StopServer { timeout } => Some(*timeout),
            _ => None,
        });
        if let Some(active) = self.child.take() {
            if let Some(timeout) = stop_timeout {
                active.shutdown(timeout)?;
            } else {
                // Defensive cleanup; no child belongs to a state without stop.
                drop(active);
            }
        }
        Ok(outcome.effects)
    }

    fn poll_child(&mut self) -> Result<(Vec<SupervisionEvent>, bool), LauncherError> {
        let mut events = Vec::new();
        let Some(active) = self.child.as_mut() else {
            return Ok((events, false));
        };
        for stream_event in active.drain_stream_events() {
            match stream_event {
                ServerStreamEvent::Readiness(report) => {
                    self.protocol_version = Some(report.protocol_version);
                    self.readiness = Some(report);
                    self.readiness_seen = true;
                    events.push(SupervisionEvent::ReadinessReported);
                }
                ServerStreamEvent::Migration(report) => {
                    self.migration_reports.push(report);
                    events.push(SupervisionEvent::MigrationProgress);
                }
                ServerStreamEvent::Error(_error) => {
                    // A malformed report ends the stream. Exit or timeout settles the launch.
                }
            }
        }
        match active.try_exit() {
            Ok(Some(exit)) => {
                events.push(SupervisionEvent::ChildExited(exit));
                Ok((events, true))
            }
            Ok(None) => Ok((events, false)),
            Err(kind) => Err(LauncherError::WaitFailed(kind)),
        }
    }

    fn apply_events(
        &mut self,
        now: Duration,
        events: Vec<SupervisionEvent>,
    ) -> Vec<SupervisionEffect> {
        let mut effects = Vec::new();
        for event in events {
            let outcome = self.supervision.apply(now, event);
            self.supervision = outcome.supervision;
            effects.extend(outcome.effects);
        }
        effects
    }

    fn launch_if_requested(&mut self, effects: &[SupervisionEffect]) -> Result<(), LauncherError> {
        if effects.contains(&SupervisionEffect::LaunchServer)
            && let Err(error) = self.launch_child()
        {
            self.abort_to_idle();
            return Err(error);
        }
        Ok(())
    }

    fn launch_child(&mut self) -> Result<(), LauncherError> {
        self.migration_reports.clear();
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
        let active = ActiveChild::spawn(&self.binary, &self.working_folder, &message)?;
        self.child = Some(active);
        self.selected_port = Some(port);
        self.protocol_version = None;
        self.readiness = None;
        self.local_address = Some(format!(
            "http://{}",
            SocketAddr::new(LOOPBACK_BIND_HOST, port)
        ));
        Ok(())
    }

    fn abort_to_idle(&mut self) {
        self.supervision = Supervision::idle();
        self.child = None;
        self.selected_port = None;
        self.protocol_version = None;
        self.readiness = None;
        self.local_address = None;
        self.migration_reports.clear();
    }
}

fn absolute_path(path: &Path) -> Result<PathBuf, LauncherError> {
    std::path::absolute(path).map_err(|error| LauncherError::PathFailed(error.kind()))
}

fn check_working_folder(working_folder: &Path) -> Result<(), HomeFolderError> {
    let metadata = std::fs::metadata(working_folder).map_err(|_| HomeFolderError::NotFolder)?;
    if !metadata.is_dir() {
        return Err(HomeFolderError::NotFolder);
    }
    Ok(())
}
