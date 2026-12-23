use std::sync::Arc;

use raktar_core::LOCAL_AGENT_SETTINGS_KIND;
use raktar_core::binding_rules::BindingRule;
use raktar_core::{
    DecisionState, LOCAL_PROVIDER_ID, RecordProviderCheck, Reply, THREAD_ID_NAMESPACE,
    reject_settings_file, trim_white_space,
};
use raktar_messages::{LocalAgentSettings, ProviderRecord};
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{EventFilter, Store, StoredEvent, TargetKind};
use raktar_wire::{
    CREATE_THREAD, DELETE_THREAD, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PROJECT_CREATE,
    RENAME_THREAD, RETIRE_THREAD, SERVER_SETTINGS_SAVE,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::task_loop::{rebuild_decision_state, run_command_task};
use super::types::{
    CommandError, CommandOutcome, CommandPayload, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError, CreateThreadInput, FollowUpResult, LiveEvent, SettingsSaveOutcome,
    ThreadCreateOutcome, ThreadCreateReply,
};
use super::{COMMAND_INBOX_CAPACITY, ENVIRONMENT_TARGET_KIND, LIVE_SUBSCRIBER_CAPACITY};
use crate::follow_up_task::{FollowUpConfig, FollowUpHandle, FollowUpSystem, prepare_queue};
use crate::provider_ready::{ReadyCheckConfig, ReadyCheckHandle, ReadyCheckSystem};
use crate::settings_file;
use crate::thread_parts::ThreadProjection;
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
        reply: oneshot::Sender<Result<SettingsSaveOutcome, CommandError>>,
    },
    RecordProviderCheck {
        input: RecordProviderCheck,
        reply: oneshot::Sender<Result<ProviderRecord, CommandError>>,
    },
    #[cfg(feature = "test-support")]
    CommitTestActions {
        command_id: String,
        thread_id: String,
        actions: Vec<ActionRecord>,
        reply: oneshot::Sender<Result<CommitResult, CommandError>>,
    },
}

pub(super) struct CommandContext {
    pub(super) store: StoreHandle,
    pub(super) live: broadcast::Sender<LiveEvent>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) follow_up: FollowUpHandle,
    pub(super) environment_id: String,
}

pub struct CommandSystem {
    commands: CommandHandle,
    store_handle: StoreHandle,
    follow_up_handle: FollowUpHandle,
    ready_check: Option<ReadyCheckSystem>,
    shutdown: Option<oneshot::Sender<()>>,
    command_join: Option<JoinHandle<Result<(), CommandTaskError>>>,
    store_join: Option<JoinHandle<()>>,
    follow_up: Option<FollowUpSystem>,
}

impl CommandSystem {
    pub fn start(store: Store, environment_identity: String) -> Result<Self, CommandSystemError> {
        Self::start_with_follow_up(store, environment_identity, FollowUpConfig::default())
    }

    pub fn start_with_follow_up(
        mut store: Store,
        environment_identity: String,
        follow_up_config: FollowUpConfig,
    ) -> Result<Self, CommandSystemError> {
        crate::sensitive_migration::migrate_sensitive_values(&mut store, &environment_identity)
            .map_err(CommandSystemError::Store)?;
        let state = rebuild_decision_state(&store)?;
        let (state, settings_file_rejected) =
            prepare_start_state(&store, state, &environment_identity)?;
        if !settings_file_rejected {
            let rows = store
                .read_model_rows(LOCAL_AGENT_SETTINGS_KIND)
                .map_err(CommandSystemError::Store)?;
            if let Err(error) = crate::value_reconcile::reconcile_rows(store.state_home(), &rows) {
                tracing::warn!(
                    component = COMPONENT,
                    event = "value_record_reconcile_failed",
                    error_tag = error.tag(),
                    message = error.message()
                );
            }
        }
        if let Err(error) =
            store.finish_pending_scrub(crate::sensitive_migration::SCRUB_PENDING_MARKER)
        {
            tracing::warn!(
                component = COMPONENT,
                event = "pending_free_space_scrub_failed",
                error_tag = error.kind().as_str(),
                message = error.message()
            );
        }
        let queue = prepare_follow_up(&mut store, &follow_up_config)?;
        let (store_handle, store_join) = StoreHandle::spawn(store, settings_file_rejected);
        let (live, _) = broadcast::channel(LIVE_SUBSCRIBER_CAPACITY);
        let (inbox_tx, inbox_rx) = mpsc::channel(COMMAND_INBOX_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let environment_target = EnvironmentTarget {
            kind: ENVIRONMENT_TARGET_KIND,
            id: environment_identity.clone(),
        };
        let commands = CommandHandle {
            inbox: inbox_tx,
            live: live.clone(),
            environment_target,
            store: store_handle.clone(),
        };
        let context_clock = follow_up_config.clock.clone();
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

    pub async fn shutdown(&mut self) {
        if let Some(ready_check) = self.ready_check.take() {
            ready_check.shutdown().await;
        }
        if let Some(mut follow_up) = self.follow_up.take() {
            follow_up.shutdown().await;
        }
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
        self.reconcile_value_records().await;
        if let Err(error) = self
            .store_handle
            .finish_pending_scrub(crate::sensitive_migration::SCRUB_PENDING_MARKER)
            .await
        {
            tracing::warn!(
                component = COMPONENT,
                event = "pending_free_space_scrub_failed",
                error_tag = error.tag(),
                message = error.message()
            );
        }
        self.store_handle.shutdown().await;
        if let Some(join) = self.store_join.take() {
            log_store_join(join.await);
        }
    }

    async fn reconcile_value_records(&self) {
        if self.store_handle.settings_file_rejected() {
            return;
        }
        let rows = match self
            .store_handle
            .read_model_rows(LOCAL_AGENT_SETTINGS_KIND)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(
                    component = COMPONENT,
                    event = "value_record_reconcile_read_failed",
                    error_tag = error.tag(),
                    message = error.message()
                );
                return;
            }
        };
        if let Err(error) =
            crate::value_reconcile::reconcile_rows(self.store_handle.state_home(), &rows)
        {
            tracing::warn!(
                component = COMPONENT,
                event = "value_record_reconcile_failed",
                error_tag = error.tag(),
                message = error.message()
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
) -> Result<raktar_core::ActionQueue, CommandSystemError> {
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
        let request = CommandRequest {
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
            },
        };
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

fn thread_create_reply(reply: CommandReply) -> Result<ThreadCreateReply, CommandError> {
    let repeat = reply.repeat;
    match reply.outcome {
        CommandOutcome::Accepted {
            reply: accepted_reply,
            cursor,
        } => match *accepted_reply {
            Reply::ThreadCreated { thread } => {
                let position = u64::try_from(cursor).map_err(|_| CommandError::NumberRange)?;
                let thread_id = thread.thread_id.clone();
                let projection = ThreadProjection {
                    thread,
                    runs: Vec::new(),
                    pending_requests: Vec::new(),
                    items: Vec::new(),
                    has_older_items: false,
                    older_page_token: None,
                    position,
                };
                Ok(ThreadCreateReply {
                    outcome: ThreadCreateOutcome::Accepted {
                        thread_id,
                        projection: Box::new(projection),
                        cursor,
                    },
                    repeat,
                })
            }
            _ => Err(CommandError::UnknownStoredReply),
        },
        CommandOutcome::Rejected { rejection, cursor } => Ok(ThreadCreateReply {
            outcome: ThreadCreateOutcome::Rejected { rejection, cursor },
            repeat,
        }),
    }
}

fn derived_thread_id(command_id: &str) -> String {
    let namespace = uuid::Uuid::from_bytes(THREAD_ID_NAMESPACE);
    uuid::Uuid::new_v5(&namespace, command_id.as_bytes()).to_string()
}
