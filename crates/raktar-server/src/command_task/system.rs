use std::sync::Arc;

use raktar_core::binding_rules::BindingRule;
use raktar_core::{DecisionState, reject_settings_file};
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{EventFilter, Store, StoredEvent, TargetKind};
use raktar_wire::{KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::task_loop::{rebuild_decision_state, run_command_task};
use super::types::{
    CommandError, CommandPayload, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError, FollowUpResult, LiveEvent,
};
use super::{COMMAND_INBOX_CAPACITY, ENVIRONMENT_TARGET_KIND, LIVE_SUBSCRIBER_CAPACITY};
use crate::follow_up_task::{FollowUpConfig, FollowUpHandle, FollowUpSystem, prepare_queue};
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
}

pub struct CommandSystem {
    commands: CommandHandle,
    store_handle: StoreHandle,
    follow_up_handle: FollowUpHandle,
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
        let state = rebuild_decision_state(&store)?;
        let (state, settings_file_rejected) =
            prepare_start_state(&store, state, &environment_identity)?;
        let queue = prepare_follow_up(&mut store, &follow_up_config)?;
        let (store_handle, store_join) = StoreHandle::spawn(store, settings_file_rejected);
        let (live, _) = broadcast::channel(LIVE_SUBSCRIBER_CAPACITY);
        let (inbox_tx, inbox_rx) = mpsc::channel(COMMAND_INBOX_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let environment_target = EnvironmentTarget {
            kind: ENVIRONMENT_TARGET_KIND,
            id: environment_identity,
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
        };
        let command_join = tokio::spawn(run_command_task(inbox_rx, context, state, shutdown_rx));
        Ok(Self {
            commands,
            store_handle,
            follow_up_handle,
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

    pub async fn shutdown(&mut self) {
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
