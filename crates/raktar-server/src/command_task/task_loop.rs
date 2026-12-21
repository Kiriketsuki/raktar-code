use raktar_core::{
    Command as CoreCommand, CoreError, Decision, DecisionState, SetDisplayName, decide, rebuild,
};
use raktar_store::{EventFilter, Store};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use super::super::logging::COMPONENT;
use super::super::timestamp::{ServerTime, now};
use super::ENVIRONMENT_STREAM_PREFIX;
use super::commit::{commit_decision, rejection_for_core, submit_rejection};
use super::system::{CommandContext, CommandMessage};
use super::types::{
    CommandError, CommandPayload, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError,
};

pub(super) fn rebuild_decision_state(store: &Store) -> Result<DecisionState, CommandSystemError> {
    let stored_events = store
        .read_events(&EventFilter::default())
        .map_err(CommandSystemError::Store)?;
    let event_texts: Vec<String> = stored_events
        .into_iter()
        .map(|event| event.payload)
        .collect();
    rebuild(&event_texts).map_err(CommandSystemError::Replay)
}

pub(super) async fn run_command_task(
    mut inbox: mpsc::Receiver<CommandMessage>,
    context: CommandContext,
    state: DecisionState,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), CommandTaskError> {
    let mut state = state;
    let mut shutdown = Box::pin(shutdown);
    loop {
        tokio::select! {
            result = &mut shutdown => {
                if result.is_err() {
                    // A dropped shutdown sender stops the task the same way.
                    tracing::debug!(
                        component = COMPONENT,
                        event = "shutdown_sender_dropped",
                        message = "shutdown sender dropped"
                    );
                }
                return Ok(());
            }
            message = inbox.recv() => {
                let Some(message) = message else { return Ok(()); };
                match process_message(state, &context, message).await {
                    Ok(next_state) => state = next_state,
                    Err(error) => {
                        tracing::error!(
                            component = COMPONENT,
                            event = "command_task_failed",
                            error_tag = error.tag(),
                            command_id = error.command_id(),
                            core_error_kind = error.core_error_kind(),
                            message = error.message()
                        );
                        return Err(error);
                    }
                }
            }
        }
    }
}

async fn process_message(
    state: DecisionState,
    context: &CommandContext,
    message: CommandMessage,
) -> Result<DecisionState, CommandTaskError> {
    match message {
        CommandMessage::Submit { request, reply } => {
            let (next_state, result) = handle_submit(state, context, request).await?;
            if reply.send(result).is_err() {
                // The requester may have dropped its reply channel before the reply.
                tracing::debug!(
                    component = COMPONENT,
                    event = "command_reply_dropped",
                    message = "reply receiver dropped"
                );
            }
            Ok(next_state)
        }
        CommandMessage::DecisionState { reply } => {
            let snapshot = state.clone();
            if reply.send(snapshot).is_err() {
                // The requester may have dropped its reply channel before the snapshot.
                tracing::debug!(
                    component = COMPONENT,
                    event = "state_reply_dropped",
                    message = "reply receiver dropped"
                );
            }
            Ok(state)
        }
    }
}

async fn handle_submit(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let time = match now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    match decide_command(&state, &request, &time) {
        Ok(decision) => commit_decision(state, context, &request, decision, &time).await,
        Err(error) => {
            let rejection = rejection_for_core(&error);
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            Ok(result)
        }
    }
}

fn decide_command(
    state: &DecisionState,
    request: &CommandRequest,
    time: &ServerTime,
) -> Result<Decision, CoreError> {
    decide(state, &build_core_command(request, time))
}

fn build_core_command(request: &CommandRequest, time: &ServerTime) -> CoreCommand {
    match &request.payload {
        CommandPayload::SetDisplayName { display_name } => {
            CoreCommand::SetDisplayName(SetDisplayName {
                command_id: request.command_id.clone(),
                event_id: Uuid::new_v4().to_string(),
                stream: environment_stream(&request.target),
                occurred_at: time.timestamp.clone(),
                display_name: display_name.clone(),
            })
        }
    }
}

pub(super) fn environment_stream(target: &str) -> String {
    format!("{ENVIRONMENT_STREAM_PREFIX}{target}")
}
