use raktar_core::DecisionState;
use raktar_store::{Store, TargetKind};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::task_loop::{rebuild_decision_state, run_command_task};
use super::types::{
    CommandError, CommandReply, CommandRequest, CommandSystemError, CommandTaskError, LiveEvent,
};
use super::{COMMAND_INBOX_CAPACITY, ENVIRONMENT_TARGET_KIND, LIVE_SUBSCRIBER_CAPACITY};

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
}

pub(super) enum CommandMessage {
    Submit {
        request: CommandRequest,
        reply: oneshot::Sender<Result<CommandReply, CommandError>>,
    },
    DecisionState {
        reply: oneshot::Sender<DecisionState>,
    },
}

pub(super) struct CommandContext {
    pub(super) store: StoreHandle,
    pub(super) live: broadcast::Sender<LiveEvent>,
}

pub struct CommandSystem {
    commands: CommandHandle,
    shutdown: Option<oneshot::Sender<()>>,
    command_join: Option<JoinHandle<Result<(), CommandTaskError>>>,
    store_join: Option<JoinHandle<()>>,
}

impl CommandSystem {
    pub fn start(store: Store, environment_identity: String) -> Result<Self, CommandSystemError> {
        let state = rebuild_decision_state(&store)?;
        let (store_handle, store_join) = StoreHandle::spawn(store);
        let (live, _) = broadcast::channel(LIVE_SUBSCRIBER_CAPACITY);
        let (inbox_tx, inbox_rx) = mpsc::channel(COMMAND_INBOX_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let context = CommandContext {
            store: store_handle,
            live: live.clone(),
        };
        let command_join = tokio::spawn(run_command_task(inbox_rx, context, state, shutdown_rx));
        let environment_target = EnvironmentTarget {
            kind: ENVIRONMENT_TARGET_KIND,
            id: environment_identity,
        };
        let commands = CommandHandle {
            inbox: inbox_tx,
            live,
            environment_target,
        };
        Ok(Self {
            commands,
            shutdown: Some(shutdown_tx),
            command_join: Some(command_join),
            store_join: Some(store_join),
        })
    }

    pub fn handle(&self) -> CommandHandle {
        self.commands.clone()
    }

    pub async fn shutdown(&mut self) {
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
        if let Some(join) = self.store_join.take() {
            match join.await {
                Ok(()) => {}
                Err(_) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "store_task_join_failed",
                        message = "store task did not exit cleanly"
                    );
                }
            }
        }
    }
}

impl CommandHandle {
    pub async fn set_display_name(
        &self,
        command_id: &str,
        display_name: &str,
    ) -> Result<CommandReply, CommandError> {
        self.submit(CommandRequest {
            command_id: command_id.to_string(),
            target_kind: self.environment_target.kind,
            target: self.environment_target.id.clone(),
            payload: super::types::CommandPayload::SetDisplayName {
                display_name: display_name.to_string(),
            },
        })
        .await
    }

    pub async fn submit(&self, request: CommandRequest) -> Result<CommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::Submit { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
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
