//! Wiring from the desktop shell server process to the client connection.

use std::sync::mpsc::Receiver;
use std::time::{Duration, SystemTime};

use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionUpdate, KeepAliveTiming,
    StartupTokenSource,
};
use raktar_wire::StartupToken;

use crate::launcher::{LauncherError, LocalServerLauncher, MigrationReport};
use crate::local_connection::LocalConnectionView;
use crate::startup_secret::{StartupSecret, current_window_number};
use crate::supervision::SupervisionEffect;

const TOKEN_CLOCK_MESSAGE: &str = "the startup token clock is not valid";
const TOKEN_DERIVE_MESSAGE: &str = "the startup token could not be derived";

/// Error from the shell connection wiring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellConnectionError {
    Launcher(LauncherError),
    Client(ClientError),
}

impl ShellConnectionError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Launcher(error) => error.tag(),
            Self::Client(error) => error.tag(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Launcher(error) => error.message(),
            Self::Client(error) => error.message(),
        }
    }
}

impl From<LauncherError> for ShellConnectionError {
    fn from(error: LauncherError) -> Self {
        Self::Launcher(error)
    }
}

impl From<ClientError> for ShellConnectionError {
    fn from(error: ClientError) -> Self {
        Self::Client(error)
    }
}

/// Desktop shell side of the local connection. The process report drives readiness.
pub struct LocalConnectionShell {
    launcher: LocalServerLauncher,
    client: Option<ConnectionClient>,
    updates: Option<Receiver<ConnectionUpdate>>,
    view: LocalConnectionView,
    forwarded_ready: bool,
    forwarded_address: Option<String>,
}

impl LocalConnectionShell {
    pub fn new(launcher: LocalServerLauncher) -> Self {
        Self {
            launcher,
            client: None,
            updates: None,
            view: LocalConnectionView::initial(),
            forwarded_ready: false,
            forwarded_address: None,
        }
    }

    /// State for the GPUI view.
    pub fn view(&self) -> &LocalConnectionView {
        &self.view
    }

    /// Launcher of the local server process.
    pub fn launcher(&self) -> &LocalServerLauncher {
        &self.launcher
    }

    /// Whether a readiness report arrived in this app run.
    pub fn readiness_seen(&self) -> bool {
        self.launcher.readiness_seen()
    }

    /// Start the local server process.
    pub fn start(&mut self, now: Duration) -> Result<(), ShellConnectionError> {
        let effects = self.launcher.start(now)?;
        self.view = self.view.clone().apply_effects(&effects);
        self.sync_readiness()?;
        self.poll_updates();
        Ok(())
    }

    /// Poll the server process, feed readiness and collect client updates.
    pub fn step(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, ShellConnectionError> {
        let effects = self.launcher.step(now)?;
        self.view = self.view.clone().apply_effects(&effects);
        self.sync_readiness()?;
        self.poll_updates();
        Ok(effects)
    }

    /// Retry from the banner. It waits for the readiness report too.
    pub fn retry(&mut self) -> Result<(), ShellConnectionError> {
        if let Some(client) = self.client.as_ref() {
            client.retry()?;
        }
        self.poll_updates();
        Ok(())
    }

    /// Stop the local server process and the client thread.
    pub fn quit(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, ShellConnectionError> {
        let effects = self.launcher.quit(now)?;
        if let Some(client) = self.client.take() {
            client.shutdown()?;
        }
        self.updates = None;
        self.forwarded_ready = false;
        self.forwarded_address = None;
        self.view = self.view.clone().apply_effects(&effects);
        Ok(effects)
    }

    /// Take the migration reports received since the previous call.
    pub fn take_migration_reports(&mut self) -> Vec<MigrationReport> {
        self.launcher.take_migration_reports()
    }

    /// Take the signal that the server process ended since the previous call.
    pub fn take_process_ended(&mut self) -> bool {
        self.launcher.take_process_ended()
    }

    /// Drain the client update channel into the view.
    pub fn poll_updates(&mut self) {
        let mut pending = Vec::new();
        if let Some(receiver) = self.updates.as_ref() {
            while let Ok(update) = receiver.try_recv() {
                pending.push(update);
            }
        }
        for update in pending {
            self.view = self.view.clone().apply_update(update);
        }
    }

    fn sync_readiness(&mut self) -> Result<(), ShellConnectionError> {
        if self.launcher.readiness_report().is_none() {
            return self.forward_not_ready();
        }
        let Some(address) = self.launcher.local_address().map(str::to_string) else {
            return self.forward_not_ready();
        };
        self.forward_ready(&address)
    }

    fn forward_ready(&mut self, address: &str) -> Result<(), ShellConnectionError> {
        if self.view.startup_notice.is_some() {
            self.view = self.view.clone().apply_readiness(true);
        }
        if self.client.is_none() {
            self.start_client(address)?;
        }
        if !self.forwarded_ready || self.forwarded_address.as_deref() != Some(address) {
            if let Some(client) = self.client.as_ref() {
                client.set_server_ready_at(address)?;
            }
            self.forwarded_ready = true;
            self.forwarded_address = Some(address.to_string());
        }
        Ok(())
    }

    fn forward_not_ready(&mut self) -> Result<(), ShellConnectionError> {
        if self.forwarded_ready {
            if let Some(client) = self.client.as_ref() {
                client.set_server_not_ready()?;
            }
            self.forwarded_ready = false;
        }
        self.forwarded_address = None;
        Ok(())
    }

    fn start_client(&mut self, base_url: &str) -> Result<(), ShellConnectionError> {
        let secret = self.launcher.startup_secret();
        let config = ConnectionConfig {
            base_url: base_url.to_string(),
            startup_token_source: token_source(secret),
            keep_alive: KeepAliveTiming::default(),
            expected_environment_identity: None,
        };
        let (client, updates) = ConnectionClient::start(config)?;
        self.client = Some(client);
        self.updates = Some(updates);
        Ok(())
    }
}

fn token_source(secret: StartupSecret) -> StartupTokenSource {
    Box::new(move || {
        let clock = SystemTime::now();
        let window =
            current_window_number(clock).map_err(|_| ClientError::input(TOKEN_CLOCK_MESSAGE))?;
        let token = secret
            .startup_token(window)
            .map_err(|_| ClientError::input(TOKEN_DERIVE_MESSAGE))?;
        Ok(StartupToken::new(token))
    })
}
