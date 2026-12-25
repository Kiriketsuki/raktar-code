mod agent_hosts;
mod check_request;
mod emergency_stop;
mod local_agent_settings;
mod permission_mode;
mod queued_messages;

use std::sync::Arc;

use raktar_core::{DecisionState, RecordProviderCheck, StartupReportRecord, reject_settings_file};
use raktar_messages::{LocalAgentSettings, ProviderRecord};
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{Store, TargetKind};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::provider::LocalAgentSettingsCommit;
use super::run_commands::RunCommandRequest;
use super::startup_clear::clear_begun_starts;
use super::startup_recovery::recover_at_startup;
use super::task_loop::{rebuild_decision_state, run_command_task};
use super::types::{
    CatalogRowHintMap, CommandError, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError, FollowUpResult, LiveEvent, ProviderInputReply, RunCommandReply,
};
use super::{COMMAND_INBOX_CAPACITY, ENVIRONMENT_TARGET_KIND, LIVE_SUBSCRIBER_CAPACITY};
use crate::follow_up_task::{
    FollowUpConfig, FollowUpHandle, FollowUpSystem, ProviderSlot, combined_executor, prepare_queue,
    with_turn_action_kinds,
};
use crate::provider_ready::{ReadyCheckConfig, ReadyCheckHandle, ReadyCheckSystem};
use crate::provider_worker::{
    ProviderInput, ProviderWorkerConfig, ProviderWorkerHandle, ProviderWorkerSystem,
};
use crate::settings_file;
use crate::timestamp::Clock;

mod handle;

#[derive(Clone)]
struct EnvironmentTarget {
    kind: TargetKind,
    id: String,
}

#[derive(Clone)]
pub struct CommandHandle {
    inbox: mpsc::Sender<CommandMessage>,
    live: broadcast::Sender<LiveEvent>,
    pub(super) catalog_hints: Arc<std::sync::Mutex<CatalogRowHintMap>>,
    environment_target: EnvironmentTarget,
    store: StoreHandle,
    provider_slot: ProviderSlot,
}

pub(super) enum CommandMessage {
    Submit {
        request: CommandRequest,
        reply: oneshot::Sender<Result<CommandReply, CommandError>>,
    },
    DecisionState {
        reply: oneshot::Sender<DecisionState>,
    },
    FollowUpResult {
        result: FollowUpResult,
        reply: oneshot::Sender<()>,
    },
    SaveLocalAgentSettings {
        command_id: String,
        provider_id: String,
        settings: LocalAgentSettings,
        reply: oneshot::Sender<Result<LocalAgentSettingsCommit, CommandError>>,
    },
    RecordProviderCheck {
        input: RecordProviderCheck,
        reply: oneshot::Sender<Result<ProviderRecord, CommandError>>,
    },
    RecordStartupReport {
        report: StartupReportRecord,
        reply: oneshot::Sender<Result<StartupReportRecord, CommandError>>,
    },
    #[cfg(feature = "test-support")]
    CommitTestActions {
        command_id: String,
        thread_id: String,
        actions: Vec<ActionRecord>,
        reply: oneshot::Sender<Result<CommitResult, CommandError>>,
    },
    #[cfg(feature = "test-support")]
    SeedTestTurn {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        reply: oneshot::Sender<Result<(), CommandError>>,
    },
    #[cfg(feature = "test-support")]
    SeedTestUnavailableRequest {
        thread_id: String,
        request_id: String,
        reply: oneshot::Sender<Result<(), CommandError>>,
    },
    #[cfg(feature = "test-support")]
    FinishTestTurn {
        run_id: String,
        attempt_id: String,
        reply: oneshot::Sender<Result<(), CommandError>>,
    },
    SubmitRun {
        request: RunCommandRequest,
        reply: oneshot::Sender<Result<RunCommandReply, CommandError>>,
    },
    ProviderInput {
        input: ProviderInput,
        reply: oneshot::Sender<ProviderInputReply>,
    },
}

pub(super) struct CommandContext {
    pub(super) store: StoreHandle,
    pub(super) live: broadcast::Sender<LiveEvent>,
    pub(super) catalog_hints: Arc<std::sync::Mutex<CatalogRowHintMap>>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) follow_up: FollowUpHandle,
    pub(super) provider_slot: ProviderSlot,
    pub(super) environment_id: String,
}

pub struct CommandSystem {
    commands: CommandHandle,
    store_handle: StoreHandle,
    follow_up_handle: FollowUpHandle,
    ready_check: Option<ReadyCheckSystem>,
    provider_workers: Option<ProviderWorkerSystem>,
    provider_slot: ProviderSlot,
    shutdown: Option<oneshot::Sender<()>>,
    command_join: Option<JoinHandle<Result<(), CommandTaskError>>>,
    store_join: Option<JoinHandle<()>>,
    follow_up: Option<FollowUpSystem>,
}

impl CommandSystem {
    pub fn start(store: Store, environment_identity: String) -> Result<Self, CommandSystemError> {
        Self::start_with_context(store, environment_identity, FollowUpConfig::default(), None)
    }

    pub fn start_with_provider(
        store: Store,
        environment_identity: String,
        provider_config: ProviderWorkerConfig,
    ) -> Result<Self, CommandSystemError> {
        Self::start_with_context(
            store,
            environment_identity,
            FollowUpConfig::default(),
            Some(provider_config),
        )
    }

    pub fn start_with_follow_up(
        store: Store,
        environment_identity: String,
        follow_up_config: FollowUpConfig,
    ) -> Result<Self, CommandSystemError> {
        Self::start_with_context(store, environment_identity, follow_up_config, None)
    }

    fn start_with_context(
        mut store: Store,
        environment_identity: String,
        follow_up_config: FollowUpConfig,
        provider_config: Option<ProviderWorkerConfig>,
    ) -> Result<Self, CommandSystemError> {
        let follow_up_config = FollowUpConfig {
            kinds: with_turn_action_kinds(follow_up_config.kinds.clone()),
            ..follow_up_config
        };
        crate::sensitive_migration::migrate_sensitive_values(&mut store, &environment_identity)
            .map_err(CommandSystemError::Store)?;
        crate::provider_driver_migration::migrate_provider_drivers(&mut store)
            .map_err(CommandSystemError::Store)?;
        let state = rebuild_decision_state(&store)?;
        crate::catalog_migration::migrate_thread_catalog(&mut store, &state)
            .map_err(CommandSystemError::Store)?;
        let (state, settings_file_rejected) =
            prepare_start_state(&store, state, &environment_identity)?;
        super::value_lifecycle::start_value_records(&mut store, settings_file_rejected)?;
        let prepared = prepare_follow_up(&mut store, &follow_up_config)?;
        let (state, queue) = recover_at_startup(
            &mut store,
            state,
            prepared.queue,
            &prepared.begun_starts,
            &follow_up_config,
        )?;
        let (state, queue) = clear_begun_starts(
            &mut store,
            state,
            queue,
            prepared.begun_starts,
            &follow_up_config,
        )?;
        let (store_handle, store_join) = StoreHandle::spawn(store, settings_file_rejected);
        let (live, _) = broadcast::channel(LIVE_SUBSCRIBER_CAPACITY);
        let catalog_hints = Arc::new(std::sync::Mutex::new(CatalogRowHintMap::new()));
        let (inbox_tx, inbox_rx) = mpsc::channel(COMMAND_INBOX_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let environment_target = EnvironmentTarget {
            kind: ENVIRONMENT_TARGET_KIND,
            id: environment_identity.clone(),
        };
        let provider_slot = ProviderSlot::default();
        let commands = CommandHandle {
            inbox: inbox_tx,
            live: live.clone(),
            catalog_hints: catalog_hints.clone(),
            environment_target,
            store: store_handle.clone(),
            provider_slot: provider_slot.clone(),
        };
        let mut provider_workers = None;
        if let Some(provider_config) = provider_config {
            let system = ProviderWorkerSystem::start_connected(
                store_handle.clone(),
                provider_config,
                commands.clone(),
            );
            provider_slot.set(system.handle());
            provider_workers = Some(system);
        }
        let context_clock = follow_up_config.clock.clone();
        let combined = combined_executor(
            follow_up_config.executor.clone(),
            provider_slot.clone(),
            store_handle.clone(),
            commands.clone(),
        );
        let follow_up_config = FollowUpConfig {
            clock: follow_up_config.clock.clone(),
            executor: combined,
            kinds: follow_up_config.kinds.clone(),
            owner_id: follow_up_config.owner_id.clone(),
        };
        let follow_up = FollowUpSystem::spawn(
            queue,
            store_handle.clone(),
            commands.clone(),
            follow_up_config,
        );
        let follow_up_handle = follow_up.handle();
        let context = CommandContext {
            store: store_handle.clone(),
            live: live.clone(),
            catalog_hints,
            clock: context_clock,
            follow_up: follow_up_handle.clone(),
            provider_slot: provider_slot.clone(),
            environment_id: environment_identity,
        };
        let command_join = tokio::spawn(run_command_task(inbox_rx, context, state, shutdown_rx));
        Ok(Self {
            commands,
            store_handle,
            follow_up_handle,
            ready_check: None,
            provider_workers,
            provider_slot,
            shutdown: Some(shutdown_tx),
            command_join: Some(command_join),
            store_join: Some(store_join),
            follow_up: Some(follow_up),
        })
    }

    pub fn handle(&self) -> CommandHandle {
        self.commands.clone()
    }

    pub fn follow_up_handle(&self) -> FollowUpHandle {
        self.follow_up_handle.clone()
    }

    pub fn store_handle(&self) -> StoreHandle {
        self.store_handle.clone()
    }

    pub fn start_ready_check(&mut self, config: ReadyCheckConfig) -> ReadyCheckHandle {
        if let Some(system) = &self.ready_check {
            return system.handle();
        }
        let system =
            ReadyCheckSystem::start(self.commands.clone(), self.store_handle.clone(), config);
        let handle = system.handle();
        self.ready_check = Some(system);
        handle
    }

    pub fn start_provider_workers(&mut self, config: ProviderWorkerConfig) -> ProviderWorkerHandle {
        if let Some(system) = &self.provider_workers {
            return system.handle();
        }
        let system = ProviderWorkerSystem::start_connected(
            self.store_handle.clone(),
            config,
            self.commands.clone(),
        );
        let handle = system.handle();
        self.provider_slot.set(handle.clone());
        self.provider_workers = Some(system);
        handle
    }

    pub async fn shutdown(&mut self) {
        self.shutdown_ready_check().await;
        self.shutdown_follow_up().await;
        self.shutdown_command_task().await;
        self.shutdown_provider_workers().await;
        self.shutdown_store().await;
    }

    pub(crate) async fn shutdown_ready_check(&mut self) {
        if let Some(ready_check) = self.ready_check.as_mut() {
            ready_check.shutdown_in_place().await;
        }
        self.ready_check = None;
    }

    pub(crate) async fn shutdown_follow_up(&mut self) {
        if let Some(follow_up) = self.follow_up.as_mut() {
            follow_up.shutdown().await;
        }
        self.follow_up = None;
    }

    pub(crate) async fn shutdown_command_task(&mut self) {
        self.provider_slot.clear();
        if let Some(sender) = self.shutdown.take()
            && sender.send(()).is_err()
        {
            // The command task may already have stopped before shutdown.
            tracing::debug!(
                component = COMPONENT,
                event = "shutdown_channel_closed",
                message = "command task already stopped"
            );
        }
        if let Some(join) = self.command_join.take() {
            log_command_join(join.await);
        }
    }

    pub(crate) async fn shutdown_provider_workers(&mut self) {
        if let Some(workers) = self.provider_workers.as_mut() {
            workers.shutdown_in_place().await;
        }
        self.provider_workers = None;
    }

    pub(crate) fn release_agent_hosts(&mut self) {
        self.ready_check = None;
        self.provider_workers = None;
    }

    pub(crate) async fn shutdown_store(&mut self) {
        super::value_lifecycle::stop_value_records(&self.store_handle).await;
        self.store_handle.shutdown().await;
        if let Some(join) = self.store_join.take() {
            log_store_join(join.await);
        }
    }
}

fn log_command_join(result: Result<Result<(), CommandTaskError>, tokio::task::JoinError>) {
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            // The command task logged this failure when it stopped.
            tracing::debug!(
                component = COMPONENT,
                event = "command_task_join_error",
                error_tag = error.tag(),
                command_id = error.command_id(),
                message = error.message()
            );
        }
        Err(_) => {
            tracing::warn!(
                component = COMPONENT,
                event = "command_task_join_failed",
                message = "command task did not exit cleanly"
            );
        }
    }
}

fn log_store_join(result: Result<(), tokio::task::JoinError>) {
    if result.is_err() {
        tracing::warn!(
            component = COMPONENT,
            event = "store_task_join_failed",
            message = "store task did not exit cleanly"
        );
    }
}

fn prepare_start_state(
    store: &Store,
    state: DecisionState,
    identity: &str,
) -> Result<(DecisionState, bool), CommandSystemError> {
    // Spec 15 B160 and B161: reject the file when replay or the stored row failed.
    let rejected = state.settings_file_rejected()
        || settings_file::settings_file_rejected(store).map_err(CommandSystemError::Store)?;
    if rejected {
        settings_file::log_settings_file_rejected(identity);
        Ok((reject_settings_file(state), true))
    } else {
        Ok((state, false))
    }
}

fn prepare_follow_up(
    store: &mut Store,
    config: &FollowUpConfig,
) -> Result<crate::follow_up_task::PreparedQueue, CommandSystemError> {
    let startup_time = config.clock.now().map_err(CommandSystemError::Clock)?;
    prepare_queue(store, &config.kinds, startup_time.unix_millis)
        .map_err(CommandSystemError::FollowUp)
}
