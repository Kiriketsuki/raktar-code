//! Server path for creating a thread together with its first message.

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, CreateThreadWithFirstMessage, Decision, DecisionState, Reply,
    RunDecision, RunReply, THREAD_STATUS_PREPARING, WorkspaceReady,
    decide_create_thread_with_first_message, decide_workspace_ready, trim_white_space,
};
use uuid::Uuid;

use super::super::timestamp::ServerTime;
use super::commit::{commit_decision, map_store_error, submit_rejection};
use super::run_commands::run_rejection;
use super::system::CommandContext;
use super::types::{
    CommandError, CommandOutcome, CommandPayload, CommandReply, CommandRequest, CommandTaskError,
    FirstMessageInput, Rejection,
};

const WORKSPACE_READY_COMMAND_NAME: &str = "workspace.ready";

pub(super) async fn handle_create_thread_with_first_message(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
    first_message: &FirstMessageInput,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let mut command = match build_command(&request, first_message, time) {
        Ok(command) => command,
        Err(rejection) => {
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            return finish_with_workspace_ready(result, context, &request, time).await;
        }
    };
    let exists = match message_id_exists(context, &command.message_id).await {
        Ok(exists) => exists,
        Err(error) => return Ok((state, Err(error))),
    };
    command.message_id_exists = exists;
    let outcome = match decide_create_thread_with_first_message(&state, &command) {
        Ok(run_decision) => {
            commit_first_message(state, context, &request, run_decision, time).await?
        }
        Err(error) => {
            let rejection = run_rejection(&error);
            submit_rejection(state, context, &request, rejection, time.unix_seconds).await
        }
    };
    finish_with_workspace_ready(outcome, context, &request, time).await
}

async fn finish_with_workspace_ready(
    (state, result): (DecisionState, Result<CommandReply, CommandError>),
    context: &CommandContext,
    request: &CommandRequest,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let Ok(reply) = &result else {
        return Ok((state, result));
    };
    if !matches!(&reply.outcome, CommandOutcome::Accepted { .. }) {
        return Ok((state, result));
    }
    let Some(run_id) = preparing_run_id(&state, &request.target) else {
        return Ok((state, result));
    };
    match commit_workspace_ready(state, context, &request.target, &run_id, time).await? {
        (next_state, Ok(())) => Ok((next_state, result)),
        (next_state, Err(error)) => Ok((next_state, Err(error))),
    }
}

fn preparing_run_id(state: &DecisionState, thread_id: &str) -> Option<String> {
    state
        .thread_runs(thread_id)
        .into_iter()
        .find(|run| run.status == THREAD_STATUS_PREPARING)
        .map(|run| run.run_id.clone())
}

async fn commit_workspace_ready(
    state: DecisionState,
    context: &CommandContext,
    thread_id: &str,
    run_id: &str,
    time: &ServerTime,
) -> Result<(DecisionState, Result<(), CommandError>), CommandTaskError> {
    let command_id = Uuid::new_v4().to_string();
    let input = WorkspaceReady {
        command_id: command_id.clone(),
        event_id: Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        run_id: run_id.to_string(),
    };
    let decision = match decide_workspace_ready(&state, &input) {
        Ok(decision) => decision,
        Err(error) => return Ok((state, Err(CommandError::WorkspaceReady(error)))),
    };
    let commit = match super::run_commands::build_run_commit(
        &command_id,
        WORKSPACE_READY_COMMAND_NAME,
        thread_id,
        &decision,
        time,
        false,
    ) {
        Ok(commit) => commit,
        Err(error) => return Ok((state, Err(error))),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    let (next_state, broadcast_error) = super::run_commands::finish_new_run_commit(
        state,
        context,
        &command_id,
        &decision,
        &result,
    )?;
    match broadcast_error {
        Some(error) => Ok((next_state, Err(error))),
        None => Ok((next_state, Ok(()))),
    }
}

async fn commit_first_message(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    run_decision: RunDecision,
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
        message_id_exists: false,
    })
}

async fn message_id_exists(
    context: &CommandContext,
    message_id: &str,
) -> Result<bool, CommandError> {
    let trimmed = trim_white_space(message_id);
    if trimmed.is_empty() {
        return Ok(false);
    }
    context
        .store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, trimmed)
        .await
        .map(|row| row.is_some())
        .map_err(map_store_error)
}
