//! Server path for creating a thread together with its first message.

use raktar_core::{
    CreateThreadWithFirstMessage, Decision, DecisionState, Reply, RunReply,
    decide_create_thread_with_first_message,
};
use uuid::Uuid;

use super::super::timestamp::ServerTime;
use super::commit::{commit_decision, submit_rejection};
use super::run_commands::run_rejection;
use super::system::CommandContext;
use super::types::{
    CommandError, CommandPayload, CommandReply, CommandRequest, CommandTaskError,
    FirstMessageInput, Rejection,
};

pub(super) async fn handle_create_thread_with_first_message(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
    first_message: &FirstMessageInput,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let command = match build_command(&request, first_message, time) {
        Ok(command) => command,
        Err(rejection) => {
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            return Ok(result);
        }
    };
    match decide_create_thread_with_first_message(&state, &command) {
        Ok(run_decision) => {
            commit_first_message(state, context, &request, run_decision, time).await
        }
        Err(error) => {
            let rejection = run_rejection(&error);
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            Ok(result)
        }
    }
}

async fn commit_first_message(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    run_decision: raktar_core::RunDecision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let RunReply::ThreadCreatedWithFirstMessage { thread, .. } = run_decision.reply else {
        return Ok((state, Err(CommandError::UnknownStoredReply)));
    };
    let decision = Decision {
        events: run_decision.events,
        read_model_changes: run_decision.read_model_changes,
        queued_actions: run_decision.queued_actions,
        cancelled_action_ids: run_decision.cancelled_action_ids,
        reply: Reply::ThreadCreated { thread: *thread },
        dropped_rule_count: 0,
    };
    commit_decision(state, context, request, decision, time).await
}

fn build_command(
    request: &CommandRequest,
    first_message: &FirstMessageInput,
    time: &ServerTime,
) -> Result<CreateThreadWithFirstMessage, Rejection> {
    let CommandPayload::CreateThread {
        project_id,
        title,
        provider,
        model,
        permission_mode,
        work_style,
        ..
    } = &request.payload
    else {
        return Err(Rejection::new(
            super::CORE_REJECTION_TAG,
            super::DEFAULT_REJECTION_MESSAGE,
        ));
    };
    let message_id = first_message
        .message_id
        .clone()
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    Ok(CreateThreadWithFirstMessage {
        command_id: request.command_id.clone(),
        event_id: Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        thread_id: request.target.clone(),
        project_id: project_id.clone(),
        title: title.clone(),
        provider: provider.clone(),
        model: model.clone(),
        permission_mode: permission_mode.clone(),
        work_style: work_style.clone(),
        message_id,
        message_text: first_message.text.clone(),
        run_id: Uuid::new_v4().to_string(),
        attempt_id: Uuid::new_v4().to_string(),
    })
}
