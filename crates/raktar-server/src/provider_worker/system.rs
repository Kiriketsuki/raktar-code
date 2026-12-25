use std::sync::{Arc, Mutex};
use std::time::Duration;

use raktar_host::HostForceHandle;
use tokio::sync::{broadcast, watch};
use tokio::time::timeout;

use crate::command_task::CommandHandle;
use crate::host_link::{HostLinkTasks, spawn_host_link};
use crate::store_task::StoreHandle;

use super::ProviderWorkerHandle;
use super::config::{CONNECTION_CLOSE_TIMEOUT, ProviderWorkerConfig};
use super::data::ProviderSnapshot;
use super::router::RouterState;

const EVENT_CAPACITY: usize = 256;
pub(super) const SHUTDOWN_WAIT: Duration = Duration::from_secs(6);
const SETTINGS_CLOSE_BUFFER: Duration = Duration::from_secs(2);

pub(crate) struct ProviderCloseWaiter {
    receivers: Vec<watch::Receiver<bool>>,
    wait: Duration,
}

impl ProviderCloseWaiter {
    pub(crate) fn new(receivers: Vec<watch::Receiver<bool>>, wait: Duration) -> Self {
        Self { receivers, wait }
    }

    pub(crate) async fn wait(self) {
        if self.receivers.is_empty() {
            return;
        }
        let deadline = tokio::time::Instant::now() + self.wait;
        for mut receiver in self.receivers {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if timeout(remaining, receiver.wait_for(|done| *done))
                .await
                .is_err()
            {
                break;
            }
        }
    }
}

pub(super) fn settings_close_wait(config: &ProviderWorkerConfig) -> Duration {
    config.close_session_timeout
        + CONNECTION_CLOSE_TIMEOUT
        + Duration::from_millis(config.stop_grace_ms)
        + SETTINGS_CLOSE_BUFFER
}

pub struct ProviderWorkerSystem {
    handle: ProviderWorkerHandle,
    host_tasks: Option<HostLinkTasks>,
}

impl ProviderWorkerSystem {
    pub fn start(store: StoreHandle, config: ProviderWorkerConfig) -> Self {
        Self::start_with_commands(store, config, None)
    }

    pub(crate) fn start_connected(
        store: StoreHandle,
        config: ProviderWorkerConfig,
        commands: CommandHandle,
    ) -> Self {
        Self::start_with_commands(store, config, Some(commands))
    }

    fn start_with_commands(
        store: StoreHandle,
        config: ProviderWorkerConfig,
        commands: Option<CommandHandle>,
    ) -> Self {
        let host_tasks = spawn_host_link();
        let links = Arc::new(Mutex::new(Some(host_tasks.links.clone())));
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let handle = ProviderWorkerHandle {
            store,
            config,
            links,
            state: Arc::new(Mutex::new(ProviderSnapshot::default())),
            events,
            router: Arc::new(tokio::sync::Mutex::new(RouterState::default())),
            commands,
        };
        Self {
            handle,
            host_tasks: Some(host_tasks),
        }
    }

    pub fn handle(&self) -> ProviderWorkerHandle {
        self.handle.clone()
    }

    pub(crate) fn force_handle(&self) -> Option<HostForceHandle> {
        self.host_tasks
            .as_ref()
            .map(|tasks| tasks.links.force_handle())
    }

    pub(crate) fn begin_host_shutdown(&self) {
        if let Some(tasks) = self.host_tasks.as_ref() {
            tasks.links.begin_shutdown();
        }
    }

    pub async fn shutdown(mut self) {
        self.shutdown_in_place().await;
    }

    pub(crate) async fn shutdown_in_place(&mut self) {
        self.handle.close_all_workers().await;
        self.begin_host_shutdown();
        if let Ok(mut links) = self.handle.links.lock() {
            *links = None;
        }
        if let Some(tasks) = self.host_tasks.take() {
            drop(tasks.links);
            // The host tasks may finish after the wait limit.
            let _ = timeout(SHUTDOWN_WAIT, tasks.router_join).await;
            let _ = timeout(SHUTDOWN_WAIT, tasks.host_join).await;
        }
    }
}
