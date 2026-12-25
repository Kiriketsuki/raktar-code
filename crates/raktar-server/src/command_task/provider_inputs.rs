use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ApprovalRequestEnded as CoreApprovalRequestEnded,
    ApprovalRequestPending as CoreApprovalRequestPending, CoreError, DecisionState,
    RecordThreadCapabilities, RunDecision, TurnEndState, TurnEnded, TurnStartFailed, TurnStarted,
    decide_activity_item_changed, decide_approval_request_ended, decide_approval_request_pending,
    decide_record_thread_capabilities, decide_turn_ended, decide_turn_start_failed,
    decide_turn_started, read_activity_item_record,
};
use raktar_messages::{ActivityItemRecord, CapabilityReport};

use super::super::provider_worker::{ProviderInput, ProviderTurnStatus};
use super::super::store_task::StoreTaskError;
use super::super::timestamp::ServerTime;
use super::provider_activity::{ActivityRequest, activity_update, namespaced_item_id};
use super::run_commands::{build_run_commit, finish_new_run_commit};
use super::system::CommandContext;
use super::types::{CommandTaskError, ProviderInputReply};

const TURN_STARTED_COMMAND_NAME: &str = "turn.started";
const THREAD_CAPABILITIES_COMMAND_NAME: &str = "thread.capabilities.reported";
const ACTIVITY_ITEM_COMMAND_NAME: &str = "activity.item.changed";
const TURN_ENDED_COMMAND_NAME: &str = "turn.ended";
const TURN_START_FAILED_COMMAND_NAME: &str = "turn.start.failed";
const APPROVAL_REQUESTED_COMMAND_NAME: &str = "approval.requested";
const APPROVAL_ENDED_COMMAND_NAME: &str = "approval.ended";

pub(super) async fn handle_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::ConversationOpened { .. } | ProviderInput::CapabilitiesReported { .. } => {
            handle_session_provider_input(state, context, input).await
        }
        ProviderInput::TurnStarted { .. } | ProviderInput::Activity { .. } => {
            handle_turn_progress_input(state, context, input).await
        }
        ProviderInput::TurnEnded { .. } | ProviderInput::TurnStartFailed { .. } => {
            handle_turn_end_input(state, context, input).await
        }
        ProviderInput::ApprovalRequested { .. } | ProviderInput::ApprovalEnded { .. } => {
            handle_approval_provider_input(state, context, input).await
        }
    }
}

async fn handle_session_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::ConversationOpened {
            thread_id,
            run_id,
            native_conversation_id,
            capability_report,
            replace_existing,
        } => {
            super::provider_conversation::handle_conversation_opened(
                state,
                context,
                thread_id,
                run_id,
                native_conversation_id,
                capability_report,
                replace_existing,
            )
            .await
        }
        ProviderInput::CapabilitiesReported {
            thread_id,
            capability_report,
        } => handle_capabilities_reported(state, context, thread_id, capability_report).await,
        _ => Ok((state, ProviderInputReply::Refused)),
    }
}

async fn handle_turn_progress_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::TurnStarted {
            thread_id,
            run_id,
            attempt_id,
            provider_conversation_id,
        } => {
            handle_turn_started(
                state,
                context,
                thread_id,
                run_id,
                attempt_id,
                provider_conversation_id,
            )
            .await
        }
        ProviderInput::Activity {
            thread_id,
            run_id,
            attempt_id,
            turn_id,
            item,
        } => handle_activity(state, context, thread_id, run_id, attempt_id, turn_id, item).await,
        _ => Ok((state, ProviderInputReply::Refused)),
    }
}

async fn handle_turn_end_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::TurnEnded {
            thread_id,
            run_id,
            attempt_id,
            status,
        } => handle_turn_ended(state, context, thread_id, run_id, attempt_id, status).await,
        ProviderInput::TurnStartFailed {
            run_id,
            attempt_id,
            error,
        } => handle_turn_start_failed(state, context, run_id, attempt_id, error).await,
        _ => Ok((state, ProviderInputReply::Refused)),
    }
}

async fn handle_approval_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    match input {
        ProviderInput::ApprovalRequested {
            thread_id,
            run_id,
            request_id,
            turn_id,
            tool_item_id,
            kind,
            detail,
            paths_unknown,
            reason,
        } => {
            let tool_item_id = tool_item_id
                .as_deref()
                .map(|id| namespaced_item_id(&turn_id, id));
            handle_approval_requested(
                state,
                context,
                thread_id,
                run_id,
                request_id,
                kind,
                detail,
                paths_unknown,
                reason,
                tool_item_id,
            )
            .await
        }
        ProviderInput::ApprovalEnded {
            thread_id,
            request_id,
            reason,
        } => handle_approval_ended(state, context, thread_id, request_id, reason).await,
        _ => Ok((state, ProviderInputReply::Refused)),
    }
}

pub(super) struct ProviderStamp {
    pub(super) command_id: String,
    pub(super) event_id: String,
    pub(super) time: ServerTime,
}

pub(super) fn stamp_provider_input(context: &CommandContext) -> Option<ProviderStamp> {
    match context.clock.now() {
        Ok(time) => Some(ProviderStamp {
            command_id: uuid::Uuid::new_v4().to_string(),
            event_id: uuid::Uuid::new_v4().to_string(),
            time,
        }),
        Err(error) => {
            log_provider_clock_error(error.tag());
            None
        }
    }
}

async fn handle_capabilities_reported(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    capability_report: CapabilityReport,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let result = decide_record_thread_capabilities(
        &state,
        &RecordThreadCapabilities {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            thread_id: thread_id.clone(),
            capability_report,
        },
    );
    if matches!(&result, Ok(decision) if decision.events.is_empty()) {
        return Ok((state, ProviderInputReply::Accepted));
    }
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        THREAD_CAPABILITIES_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_turn_started(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    attempt_id: String,
    provider_conversation_id: String,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let Some(run_thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_STARTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    };
    if run_thread_id != thread_id {
        log_provider_thread_mismatch(TURN_STARTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    }
    let Some(open_items) = load_turn_started_open_items(&state, context, &run_thread_id).await
    else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let result = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            provider_conversation_id: Some(provider_conversation_id),
            steer_attempt_id: Some(uuid::Uuid::new_v4().to_string()),
            open_items,
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_STARTED_COMMAND_NAME,
        &run_thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn load_turn_started_open_items(
    state: &DecisionState,
    context: &CommandContext,
    thread_id: &str,
) -> Option<Vec<ActivityItemRecord>> {
    let has_queued_steer = state.thread_runs(thread_id).iter().any(|run| {
        run.status == raktar_core::THREAD_STATUS_QUEUED && run.steer_when_running && !run.on_hold
    });
    if !has_queued_steer {
        return Some(Vec::new());
    }
    match super::open_items::load_thread_open_items(&context.store, thread_id).await {
        Ok(items) => Some(items),
        Err(error) => {
            log_provider_store_error(TURN_STARTED_COMMAND_NAME, error.tag());
            None
        }
    }
}

async fn handle_activity(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    attempt_id: String,
    turn_id: String,
    item: crate::provider_worker::ProviderActivityItem,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let item_id = namespaced_item_id(&turn_id, &item.item_id);
    let previous = match previous_item(context, &item_id).await {
        Ok(previous) => previous,
        Err(error) => {
            log_provider_store_error(ACTIVITY_ITEM_COMMAND_NAME, error.tag());
            return Ok((state, ProviderInputReply::CommitFailed));
        }
    };
    let update = activity_update(&ActivityRequest {
        command_id: &stamp.command_id,
        event_id: &stamp.event_id,
        occurred_at: &stamp.time.timestamp,
        thread_id: &thread_id,
        run_id: &run_id,
        attempt_id: &attempt_id,
        turn_id: &turn_id,
        previous: previous.as_ref(),
        change: &item,
    });
    let result = decide_activity_item_changed(&state, &update);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        ACTIVITY_ITEM_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_turn_ended(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    attempt_id: String,
    status: ProviderTurnStatus,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let Some(end_state) = turn_end_state(status) else {
        log_provider_skipped(TURN_ENDED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Accepted));
    };
    let Some(run_thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_ENDED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Accepted));
    };
    if run_thread_id != thread_id {
        log_provider_thread_mismatch(TURN_ENDED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    }
    let result = decide_turn_ended(
        &state,
        &TurnEnded {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            state: end_state,
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_ENDED_COMMAND_NAME,
        &run_thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_turn_start_failed(
    state: DecisionState,
    context: &CommandContext,
    run_id: String,
    attempt_id: String,
    error: raktar_messages::FailureItem,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let Some(thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(TURN_START_FAILED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Accepted));
    };
    let result = decide_turn_start_failed(
        &state,
        &TurnStartFailed {
            command_id: stamp.command_id.clone(),
            event_id: stamp.event_id.clone(),
            occurred_at: stamp.time.timestamp.clone(),
            run_id,
            attempt_id,
            error,
        },
    );
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        TURN_START_FAILED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn handle_approval_requested(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    run_id: String,
    request_id: String,
    kind: String,
    detail: String,
    paths_unknown: bool,
    reason: Option<String>,
    tool_item_id: Option<String>,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let Some(run_thread_id) = run_thread(&state, &run_id) else {
        log_provider_skipped(APPROVAL_REQUESTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    };
    if run_thread_id != thread_id {
        log_provider_thread_mismatch(APPROVAL_REQUESTED_COMMAND_NAME);
        return Ok((state, ProviderInputReply::Refused));
    }
    let input = CoreApprovalRequestPending {
        command_id: stamp.command_id.clone(),
        event_id: stamp.event_id.clone(),
        occurred_at: stamp.time.timestamp.clone(),
        run_id,
        request_id,
        kind,
        detail,
        paths_unknown,
        reason,
        tool_item_id,
    };
    let result = decide_approval_request_pending(&state, &input);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        APPROVAL_REQUESTED_COMMAND_NAME,
        &run_thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn handle_approval_ended(
    state: DecisionState,
    context: &CommandContext,
    thread_id: String,
    request_id: String,
    reason: raktar_core::ApprovalRequestEndReason,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Some(stamp) = stamp_provider_input(context) else {
        return Ok((state, ProviderInputReply::CommitFailed));
    };
    let input = CoreApprovalRequestEnded {
        command_id: stamp.command_id.clone(),
        event_id: stamp.event_id.clone(),
        occurred_at: stamp.time.timestamp.clone(),
        thread_id: thread_id.clone(),
        request_id,
        reason,
        previous_row: None,
    };
    let result = decide_approval_request_ended(&state, &input);
    commit_provider_decision(
        state,
        context,
        &stamp.command_id,
        APPROVAL_ENDED_COMMAND_NAME,
        &thread_id,
        result,
        &stamp.time,
    )
    .await
}

async fn previous_item(
    context: &CommandContext,
    item_id: &str,
) -> Result<Option<ActivityItemRecord>, StoreTaskError> {
    let Some(text) = context
        .store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, item_id)
        .await?
    else {
        return Ok(None);
    };
    match read_activity_item_record(&text) {
        Ok(item) => Ok(Some(item)),
        Err(_) => {
            tracing::warn!(
                component = super::super::logging::COMPONENT,
                event = "activity_item_previous_row_invalid",
                message = "the previous activity item row could not be read"
            );
            Ok(None)
        }
    }
}

async fn commit_provider_decision(
    state: DecisionState,
    context: &CommandContext,
    command_id: &str,
    command_name: &str,
    thread_id: &str,
    decision: Result<RunDecision, CoreError>,
    time: &ServerTime,
) -> Result<(DecisionState, ProviderInputReply), CommandTaskError> {
    let Ok(decision) = decision else {
        log_provider_skipped(command_name);
        return Ok((state, ProviderInputReply::Refused));
    };
    let commit = match build_run_commit(command_id, command_name, thread_id, &decision, time, false)
    {
        Ok(commit) => commit,
        Err(error) => {
            log_provider_commit_error(command_name, error.tag());
            return Ok((state, ProviderInputReply::Refused));
        }
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => {
            log_provider_commit_error(command_name, error.tag());
            return Ok((state, ProviderInputReply::CommitFailed));
        }
    };
    if result.repeat {
        log_provider_skipped(command_name);
        return Ok((state, ProviderInputReply::Accepted));
    }
    let (next, broadcast_error) =
        finish_new_run_commit(state, context, command_id, &decision, &result)?;
    if let Some(error) = broadcast_error {
        log_provider_commit_error(command_name, error.tag());
    }
    Ok((next, ProviderInputReply::Accepted))
}

fn turn_end_state(status: ProviderTurnStatus) -> Option<TurnEndState> {
    match status {
        ProviderTurnStatus::Completed => Some(TurnEndState::Completed),
        ProviderTurnStatus::Failed => Some(TurnEndState::Failed),
        ProviderTurnStatus::Interrupted => Some(TurnEndState::Interrupted),
        ProviderTurnStatus::Cancelled => Some(TurnEndState::Cancelled),
        ProviderTurnStatus::Running => None,
    }
}

pub(super) fn run_thread(state: &DecisionState, run_id: &str) -> Option<String> {
    state.run(run_id).map(|run| run.thread_id.clone())
}

pub(super) fn log_provider_skipped(command_name: &str) {
    tracing::debug!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_skipped",
        command_name = command_name,
        message = "the provider input did not match the current state"
    );
}

pub(super) fn log_provider_thread_mismatch(command_name: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_thread_mismatch",
        command_name = command_name,
        message = "the provider input thread does not match the run thread"
    );
}

fn log_provider_clock_error(error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_clock_failed",
        error_tag = error_tag,
        message = "the clock could not stamp a provider input"
    );
}

pub(super) fn log_provider_store_error(command_name: &str, error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_store_failed",
        command_name = command_name,
        error_tag = error_tag,
        message = "the stored record could not be read"
    );
}

pub(super) fn log_provider_commit_error(command_name: &str, error_tag: &str) {
    tracing::warn!(
        component = super::super::logging::COMPONENT,
        event = "provider_input_commit_failed",
        command_name = command_name,
        error_tag = error_tag,
        message = "the provider input could not be committed"
    );
}
