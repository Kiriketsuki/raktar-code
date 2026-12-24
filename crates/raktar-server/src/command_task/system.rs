mod agent_hosts;

use std::sync::Arc;

use raktar_core::binding_rules::BindingRule;
use raktar_core::{
    DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID, RecordProviderCheck, StartupReportRecord,
    reject_settings_file, trim_white_space,
};
use raktar_messages::{LocalAgentSettings, ProviderRecord};
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{EventFilter, Store, StoredEvent, TargetKind};
use raktar_wire::{
    CREATE_THREAD, DELETE_THREAD, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PROJECT_CREATE,
    RENAME_THREAD, RETIRE_THREAD, SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::run_commands::{RunAction, RunCommandRequest};
use super::startup_clear::clear_begun_starts;
use super::startup_recovery::recover_at_startup;
use super::task_loop::{rebuild_decision_state, run_command_task};
use super::thread_commands::{derived_thread_id, thread_create_reply};
use super::types::{
    CatalogRowHintMap, CommandError, CommandPayload, CommandReply, CommandRequest,
    CommandSystemError, CommandTaskError, CreateThreadInput, FirstMessageInput, FollowUpResult,
    LiveEvent, ProviderInputReply, RunCommandReply, SettingsSaveOutcome, ThreadCreateReply,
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
        reply: oneshot::Sender<Result<(SettingsSaveOutcome, Option<i64>), CommandError>>,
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
        let commands = CommandHandle {
            inbox: inbox_tx,
            live: live.clone(),
            catalog_hints: catalog_hints.clone(),
            environment_target,
            store: store_handle.clone(),
        };
        let provider_slot = ProviderSlot::default();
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
        if let Some(ready_check) = self.ready_check.take() {
            ready_check.shutdown().await;
        }
        if let Some(mut follow_up) = self.follow_up.take() {
            follow_up.shutdown().await;
        }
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
            match join.await {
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
        if let Some(workers) = self.provider_workers.take() {
            workers.shutdown().await;
        }
        super::value_lifecycle::stop_value_records(&self.store_handle).await;
        self.store_handle.shutdown().await;
        if let Some(join) = self.store_join.take() {
            log_store_join(join.await);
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

impl CommandHandle {
    pub(crate) fn store_handle(&self) -> StoreHandle {
        self.store.clone()
    }

    pub async fn save_server_settings(
        &self,
        command_id: &str,
        display_name: Option<&str>,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            SERVER_SETTINGS_SAVE,
            CommandPayload::SaveServerSettings {
                display_name: display_name.map(str::to_string),
            },
        );
        self.submit(request).await
    }

    pub async fn reset_server_settings(
        &self,
        command_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            SERVER_SETTINGS_RESET,
            CommandPayload::ResetServerSettings,
        );
        self.submit(request).await
    }

    pub async fn save_keyboard_binding(
        &self,
        command_id: &str,
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            KEYBOARD_BINDING_SAVE,
            CommandPayload::SaveBindingRule {
                binding,
                replaced_binding,
            },
        );
        self.submit(request).await
    }

    pub async fn reset_keyboard_binding(
        &self,
        command_id: &str,
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    ) -> Result<CommandReply, CommandError> {
        let request = self.environment_request(
            command_id,
            KEYBOARD_BINDING_RESET,
            CommandPayload::ResetBindingRule {
                default_binding,
                replaced_binding,
            },
        );
        self.submit(request).await
    }

    pub async fn save_local_agent_settings(
        &self,
        command_id: &str,
        settings: LocalAgentSettings,
    ) -> Result<SettingsSaveOutcome, CommandError> {
        self.save_local_agent_settings_with_cursor(command_id, settings)
            .await
            .map(|(outcome, _)| outcome)
    }

    pub(crate) async fn save_local_agent_settings_with_cursor(
        &self,
        command_id: &str,
        settings: LocalAgentSettings,
    ) -> Result<(SettingsSaveOutcome, Option<i64>), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SaveLocalAgentSettings {
                command_id: command_id.to_string(),
                provider_id: LOCAL_PROVIDER_ID.to_string(),
                settings,
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn record_provider_check(
        &self,
        mut input: RecordProviderCheck,
    ) -> Result<ProviderRecord, CommandError> {
        input.stream = super::task_loop::environment_stream(&self.environment_target.id);
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::RecordProviderCheck { input, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn record_startup_report(
        &self,
        report: StartupReportRecord,
    ) -> Result<StartupReportRecord, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::RecordStartupReport { report, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn create_project(
        &self,
        command_id: &str,
        project_id: &str,
        title: &str,
        workspace_root: &str,
        create_folder: bool,
    ) -> Result<CommandReply, CommandError> {
        let request = CommandRequest {
            command_id: command_id.to_string(),
            command_name: PROJECT_CREATE.to_string(),
            target_kind: TargetKind::Project,
            target: project_id.to_string(),
            payload: CommandPayload::CreateProject {
                title: title.to_string(),
                workspace_root: workspace_root.to_string(),
                create_folder,
            },
        };
        self.submit(request).await
    }

    pub async fn create_thread(
        &self,
        input: CreateThreadInput<'_>,
    ) -> Result<ThreadCreateReply, CommandError> {
        let thread_id = match input.thread_id {
            Some(thread_id) => trim_white_space(thread_id).to_string(),
            None => derived_thread_id(input.command_id),
        };
        let request = create_thread_request(&input, thread_id, None);
        let reply = self.submit(request).await?;
        thread_create_reply(reply)
    }

    pub(crate) async fn create_thread_with_first_message(
        &self,
        input: CreateThreadInput<'_>,
        message_id: Option<&str>,
        text: &str,
    ) -> Result<ThreadCreateReply, CommandError> {
        let thread_id = match input.thread_id {
            Some(thread_id) => trim_white_space(thread_id).to_string(),
            None => derived_thread_id(input.command_id),
        };
        let first_message = FirstMessageInput {
            message_id: message_id.map(str::to_string),
            text: text.to_string(),
        };
        let request = create_thread_request(&input, thread_id, Some(first_message));
        let reply = self.submit(request).await?;
        thread_create_reply(reply)
    }

    pub async fn rename_thread(
        &self,
        command_id: &str,
        thread_id: &str,
        title: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            RENAME_THREAD,
            thread_id,
            CommandPayload::RenameThread {
                title: title.to_string(),
            },
        );
        self.submit(request).await
    }

    pub async fn delete_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            DELETE_THREAD,
            thread_id,
            CommandPayload::DeleteThread,
        );
        self.submit(request).await
    }

    pub async fn retire_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<CommandReply, CommandError> {
        let request = self.thread_request(
            command_id,
            RETIRE_THREAD,
            thread_id,
            CommandPayload::RetireThread,
        );
        self.submit(request).await
    }

    pub async fn send_message(
        &self,
        command_id: &str,
        thread_id: &str,
        message_id: &str,
        text: &str,
        delivery: DeliveryChoice,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::SEND_MESSAGE.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::SendMessage {
                message_id: message_id.to_string(),
                text: text.to_string(),
                delivery,
            },
        };
        self.submit_run(request).await
    }

    pub async fn stop_thread(
        &self,
        command_id: &str,
        thread_id: &str,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::STOP_THREAD.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::StopThread,
        };
        self.submit_run(request).await
    }

    pub(super) async fn submit_run(
        &self,
        request: RunCommandRequest,
    ) -> Result<RunCommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SubmitRun { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub(crate) async fn submit_provider_input(
        &self,
        input: ProviderInput,
    ) -> Result<ProviderInputReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::ProviderInput { input, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }

    fn thread_request(
        &self,
        command_id: &str,
        command_name: &str,
        thread_id: &str,
        payload: CommandPayload,
    ) -> CommandRequest {
        CommandRequest {
            command_id: command_id.to_string(),
            command_name: command_name.to_string(),
            target_kind: TargetKind::Thread,
            target: trim_white_space(thread_id).to_string(),
            payload,
        }
    }

    fn environment_request(
        &self,
        command_id: &str,
        command_name: &str,
        payload: CommandPayload,
    ) -> CommandRequest {
        CommandRequest {
            command_id: command_id.to_string(),
            command_name: command_name.to_string(),
            target_kind: self.environment_target.kind,
            target: self.environment_target.id.clone(),
            payload,
        }
    }

    pub async fn submit(&self, request: CommandRequest) -> Result<CommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::Submit { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub async fn submit_follow_up_result(
        &self,
        result: FollowUpResult,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::FollowUpResult { result, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }

    #[cfg(feature = "test-support")]
    /// Seed an in-flight turn without a stored command for worker tests.
    pub async fn seed_test_turn(
        &self,
        thread_id: &str,
        run_id: &str,
        attempt_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SeedTestTurn {
                thread_id: thread_id.to_string(),
                run_id: run_id.to_string(),
                attempt_id: attempt_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    /// Seed a pending approval request with no live answer path for refusal tests.
    pub async fn seed_test_unavailable_request(
        &self,
        thread_id: &str,
        request_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::SeedTestUnavailableRequest {
                thread_id: thread_id.to_string(),
                request_id: request_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    /// End a seeded turn in the decision state for a refused worker input test.
    pub async fn finish_test_turn(
        &self,
        run_id: &str,
        attempt_id: &str,
    ) -> Result<(), CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::FinishTestTurn {
                run_id: run_id.to_string(),
                attempt_id: attempt_id.to_string(),
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    #[cfg(feature = "test-support")]
    pub async fn commit_test_action_batch(
        &self,
        command_id: &str,
        thread_id: &str,
        actions: Vec<ActionRecord>,
    ) -> Result<CommitResult, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::CommitTestActions {
                command_id: command_id.to_string(),
                thread_id: thread_id.to_string(),
                actions,
                reply,
            })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    #[cfg(feature = "test-support")]
    /// Publish one live event for the socket lag tests.
    pub fn broadcast_live_for_test(&self, live: LiveEvent) -> bool {
        self.live.send(live).is_ok()
    }

    pub async fn latest_sequence(&self) -> Result<i64, crate::store_task::StoreTaskError> {
        self.store.latest_sequence().await
    }

    pub async fn read_events(
        &self,
        filter: EventFilter,
    ) -> Result<Vec<StoredEvent>, crate::store_task::StoreTaskError> {
        self.store.read_events(filter).await
    }

    pub async fn decision_state(&self) -> Result<DecisionState, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::DecisionState { reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }
}

fn create_thread_request(
    input: &CreateThreadInput<'_>,
    thread_id: String,
    first_message: Option<FirstMessageInput>,
) -> CommandRequest {
    CommandRequest {
        command_id: input.command_id.to_string(),
        command_name: CREATE_THREAD.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id,
        payload: CommandPayload::CreateThread {
            project_id: input.project_id.to_string(),
            title: input.title.to_string(),
            provider: input.provider.to_string(),
            model: input.model.to_string(),
            permission_mode: input.permission_mode.to_string(),
            work_style: input.work_style.to_string(),
            first_message,
        },
    }
}
