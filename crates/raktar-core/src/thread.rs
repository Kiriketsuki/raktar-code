//! Pure rules for threads and their lifecycle commands.

use crate::local_agent_settings::is_valid_provider_id;
use crate::run_actions::{release_worker_action, turn_start_action_id, turn_steer_action_id};
use crate::run_state::{RunBuilder, is_in_flight_status, retire_blocker};
use crate::run_types::{
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT, ATTEMPT_CREATED_EVENT,
    ATTEMPT_REASON_STEER_RESTART, ATTEMPT_UPDATED_EVENT, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_REACTIVATED_EVENT, THREAD_STATUS_CANCELLED, THREAD_STATUS_PREPARING,
    THREAD_STATUS_QUEUED, THREAD_STATUS_STARTING,
};
use crate::text::{id_within_limit, trim_white_space, utf16_length};
use crate::thread_capabilities::{
    THREAD_CAPABILITIES_RECORD_KIND, THREAD_CAPABILITIES_UPDATED_EVENT,
};
use crate::{CoreError, Decision, DecisionState, Reply};
use raktar_messages::{
    ActivityItemRecord, Event, FromValue, MessageError, ProviderStatus, ReadModelChange, RunRecord,
    ThreadRecord, ToValue, from_text, to_text,
};

pub use crate::run_types::THREAD_STATUS_IDLE;

pub const THREAD_CREATED_EVENT: &str = "thread.created";
pub const THREAD_RENAMED_EVENT: &str = "thread.renamed";
pub const THREAD_PERMISSION_MODE_SET_EVENT: &str = "thread.permission_mode_set";
pub const THREAD_VISITED_EVENT: &str = "thread.visited";
pub const THREAD_RETIRED_EVENT: &str = "thread.retired";
pub const THREAD_DELETED_EVENT: &str = "thread.deleted";
pub const ACTIVITY_ITEM_CHANGED_EVENT: &str = "activity_item.changed";
pub const THREAD_CONVERSATION_EVENT: &str = "thread.conversation_opened";
pub const THREAD_CONVERSATION_RECORD_KIND: &str = "thread_conversation";
pub const THREAD_EVENT_TYPES: [&str; 16] = [
    THREAD_CREATED_EVENT,
    THREAD_RENAMED_EVENT,
    THREAD_PERMISSION_MODE_SET_EVENT,
    THREAD_RETIRED_EVENT,
    THREAD_DELETED_EVENT,
    THREAD_REACTIVATED_EVENT,
    THREAD_CONVERSATION_EVENT,
    THREAD_CAPABILITIES_UPDATED_EVENT,
    RUN_CREATED_EVENT,
    RUN_UPDATED_EVENT,
    ATTEMPT_CREATED_EVENT,
    ATTEMPT_UPDATED_EVENT,
    APPROVAL_REQUEST_PENDING_EVENT,
    APPROVAL_REQUEST_ENDED_EVENT,
    ACTIVITY_ITEM_CHANGED_EVENT,
    THREAD_VISITED_EVENT,
];
pub const THREAD_RECORD_KIND: &str = "thread";
pub const THREAD_STREAM_PREFIX: &str = "thread:";
/// Fixed namespace for thread ids derived from a command id.
/// A build choice of Raktar Code.
pub const THREAD_ID_NAMESPACE: [u8; 16] = [
    0x6f, 0x2a, 0x4f, 0x77, 0x2f, 0x7b, 0x4d, 0x7e, 0x9a, 0x1e, 0x0b, 0x5d, 0x7d, 0x2d, 0x6c, 0x3a,
];
pub const THREAD_TITLE_MAX_CHARS: usize = 1_000;
pub const THREAD_MODEL_MAX_CHARS: usize = 128;
/// Build choice of Raktar Code: default page size for thread history reads.
pub const DEFAULT_THREAD_PAGE_SIZE: u32 = 50;

pub const PERMISSION_MODE_ASK_FIRST: &str = "ask_first";
pub const PERMISSION_MODE_ACCEPT_EDITS: &str = "accept_edits";
pub const PERMISSION_MODE_ROUTINE_ACTIONS: &str = "routine_actions";
pub const PERMISSION_MODE_UNRESTRICTED: &str = "unrestricted";
pub const PERMISSION_MODES: [&str; 4] = [
    PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_ACCEPT_EDITS,
    PERMISSION_MODE_ROUTINE_ACTIONS,
    PERMISSION_MODE_UNRESTRICTED,
];
pub const WORK_STYLE_PLAN_ONLY: &str = "plan_only";
pub const WORK_STYLE_NORMAL: &str = "normal_work";
pub const WORK_STYLES: [&str; 2] = [WORK_STYLE_PLAN_ONLY, WORK_STYLE_NORMAL];
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub permission_mode: String,
    pub work_style: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetThreadPermissionMode {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub permission_mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetireThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    /// Open items of in-flight runs to close cancelled in the delete commit.
    pub open_items: Vec<ActivityItemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadError {
    InvalidId,
    InvalidTitle { units: usize, limit: usize },
    InvalidModel { units: usize, limit: usize },
    InvalidProvider,
    InvalidPermissionMode,
    InvalidWorkStyle,
    ProjectNotFound,
    ThreadExists,
    ThreadNotFound,
    ProviderUnknown,
    ProviderDisabled,
    InvalidVisitTime,
    MarkUnreadUnavailable,
    MalformedEventPayload,
    Message(MessageError),
}

/// Stream name of one thread event stream. Issue #176 interface.
pub fn thread_stream(thread_id: &str) -> String {
    format!("{THREAD_STREAM_PREFIX}{thread_id}")
}

/// Read one stored thread record row text. Spec 03 B15.
pub fn read_thread_record(record_text: &str) -> Result<ThreadRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub(crate) fn decide_create_thread(
    state: &DecisionState,
    command: &CreateThread,
) -> Result<Decision, CoreError> {
    validate_create_ids(command)?;
    validate_provider_id_text(&command.provider)?;
    validate_model(&command.model)?;
    validate_permission_mode(&command.permission_mode)?;
    validate_work_style(&command.work_style)?;
    let title = validated_title(&command.title)?;
    let project_id = trim_white_space(&command.project_id).to_string();
    let thread_id = trim_white_space(&command.thread_id).to_string();
    require_active_project(state, &project_id)?;
    if state.thread(&thread_id).is_some() {
        return Err(CoreError::Thread(ThreadError::ThreadExists));
    }
    let provider = validate_provider_available(state, &command.provider)?;
    let record = new_thread_record(command, thread_id, project_id, title, provider);
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    builder.emit(
        THREAD_CREATED_EVENT,
        &record.thread_id,
        None,
        record.to_value(),
    )?;
    builder.finish_as_decision(Reply::ThreadCreated { thread: record })
}

pub(crate) fn decide_rename_thread(
    state: &DecisionState,
    command: &RenameThread,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    let title = validated_title(&command.title)?;
    let current = require_thread(state, &command.thread_id)?;
    let record = ThreadRecord {
        title,
        updated_at: command.occurred_at.clone(),
        ..current.clone()
    };
    let position = state.next_thread_stream_position(&current.thread_id)?;
    let event = thread_event(
        &EventInput {
            command_id: &command.command_id,
            event_id: &command.event_id,
            occurred_at: &command.occurred_at,
            event_type: THREAD_RENAMED_EVENT,
        },
        &record,
        position,
    );
    let change = thread_read_model_change(&record)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes: vec![change],
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply: Reply::ThreadRenamed,
        dropped_rule_count: 0,
    })
}

pub(crate) fn decide_set_thread_permission_mode(
    state: &DecisionState,
    command: &SetThreadPermissionMode,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    let permission_mode = validate_permission_mode(&command.permission_mode)?;
    let current = require_thread(state, &command.thread_id)?.clone();
    let record = ThreadRecord {
        permission_mode,
        updated_at: command.occurred_at.clone(),
        ..current
    };
    let position = state.next_thread_stream_position(&record.thread_id)?;
    let event = thread_event(
        &EventInput {
            command_id: &command.command_id,
            event_id: &command.event_id,
            occurred_at: &command.occurred_at,
            event_type: THREAD_PERMISSION_MODE_SET_EVENT,
        },
        &record,
        position,
    );
    let change = thread_read_model_change(&record)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes: vec![change],
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply: Reply::ThreadPermissionModeSet,
        dropped_rule_count: 0,
    })
}

pub(crate) fn decide_delete_thread(
    state: &DecisionState,
    command: &DeleteThread,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    let current = state
        .thread(trim_white_space(&command.thread_id))
        .ok_or(CoreError::Thread(ThreadError::ThreadNotFound))?
        .clone();
    let builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    if current.deleted_at.is_some() {
        return repeat_delete_thread(builder, current);
    }
    finish_delete_thread(builder, state, command, &current)
}

fn repeat_delete_thread(
    mut builder: RunBuilder<'_>,
    current: ThreadRecord,
) -> Result<Decision, CoreError> {
    let deleted = ThreadRecord {
        updated_at: builder.occurred_at.clone(),
        ..current
    };
    builder.emit(
        THREAD_DELETED_EVENT,
        &deleted.thread_id,
        None,
        deleted.to_value(),
    )?;
    builder.finish_as_decision(Reply::ThreadDeleted)
}

fn finish_delete_thread(
    mut builder: RunBuilder<'_>,
    state: &DecisionState,
    command: &DeleteThread,
    current: &ThreadRecord,
) -> Result<Decision, CoreError> {
    let thread_id = current.thread_id.clone();
    let runs: Vec<RunRecord> = state.thread_runs(&thread_id).into_iter().cloned().collect();
    cancel_runs_for_delete(&mut builder, &thread_id, &runs, &command.open_items)?;
    crate::approval::cancel_pending_requests(
        &mut builder,
        &thread_id,
        crate::ApprovalRequestEndReason::OrderlyClose,
    )?;
    builder.queued_actions.push(release_worker_action(
        &command.command_id,
        &command.occurred_at,
        current,
    ));
    emit_thread_deleted(&mut builder, &thread_id, command)?;
    let mut decision = builder.finish_as_decision(Reply::ThreadDeleted)?;
    decision
        .read_model_changes
        .push(conversation_record_delete(&thread_id));
    decision
        .read_model_changes
        .push(capabilities_record_delete(&thread_id));
    Ok(decision)
}

fn conversation_record_delete(thread_id: &str) -> ReadModelChange {
    ReadModelChange::Delete {
        kind: THREAD_CONVERSATION_RECORD_KIND.to_string(),
        key: thread_id.to_string(),
    }
}

fn capabilities_record_delete(thread_id: &str) -> ReadModelChange {
    ReadModelChange::Delete {
        kind: THREAD_CAPABILITIES_RECORD_KIND.to_string(),
        key: thread_id.to_string(),
    }
}

fn cancel_runs_for_delete(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    runs: &[RunRecord],
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    for run in runs {
        if is_in_flight_status(&run.status) {
            cancel_run_and_attempt(builder, thread_id, run, false)?;
            crate::run_recovery::cancel_open_items(builder, thread_id, run, open_items)?;
        } else if run.status == THREAD_STATUS_QUEUED {
            cancel_run_and_attempt(builder, thread_id, run, true)?;
        }
    }
    Ok(())
}

fn emit_thread_deleted(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    command: &DeleteThread,
) -> Result<(), CoreError> {
    let current_thread = builder
        .state
        .thread(thread_id)
        .cloned()
        .ok_or(CoreError::Thread(ThreadError::ThreadNotFound))?;
    let deleted = ThreadRecord {
        deleted_at: Some(command.occurred_at.clone()),
        updated_at: command.occurred_at.clone(),
        ..current_thread
    };
    builder.emit(THREAD_DELETED_EVENT, thread_id, None, deleted.to_value())
}

pub(crate) fn cancel_run_and_attempt(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    clear_queued_message: bool,
) -> Result<(), CoreError> {
    let updated_run = cancelled_run_record(run, &builder.occurred_at, clear_queued_message);
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated_run.to_value(),
    )?;
    let (attempt_id, attempt_reason) = cancel_current_attempt(builder, thread_id, run)?;
    if matches!(
        run.status.as_str(),
        THREAD_STATUS_PREPARING | THREAD_STATUS_STARTING
    ) {
        let action_id = if attempt_reason == ATTEMPT_REASON_STEER_RESTART {
            turn_steer_action_id(&attempt_id)
        } else {
            turn_start_action_id(&attempt_id, run.ordinal)
        };
        builder.cancelled_action_ids.push(action_id);
    }
    Ok(())
}

fn cancelled_run_record(
    run: &RunRecord,
    occurred_at: &str,
    clear_queued_message: bool,
) -> RunRecord {
    RunRecord {
        status: THREAD_STATUS_CANCELLED.to_string(),
        completed_at: Some(occurred_at.to_string()),
        steer_when_running: false,
        queued_message: if clear_queued_message {
            None
        } else {
            run.queued_message.clone()
        },
        on_hold: if clear_queued_message {
            false
        } else {
            run.on_hold
        },
        ..run.clone()
    }
}

fn cancel_current_attempt(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
) -> Result<(String, String), CoreError> {
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(crate::RunError::AttemptNotFound))?;
    let attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(crate::RunError::AttemptNotFound))?;
    let updated = raktar_messages::AttemptRecord {
        status: crate::ATTEMPT_STATUS_CANCELLED.to_string(),
        completed_at: Some(builder.occurred_at.clone()),
        ..attempt
    };
    builder.emit(
        ATTEMPT_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )?;
    Ok((attempt_id, updated.reason))
}

pub(crate) fn decide_retire_thread(
    state: &DecisionState,
    command: &RetireThread,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    let current = require_thread(state, &command.thread_id)?.clone();
    if let Some(blocker) = retire_blocker(state, &current.thread_id) {
        return Err(CoreError::Run(crate::RunError::RetireBlocked { blocker }));
    }
    if current.retired {
        return Ok(Decision {
            events: Vec::new(),
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
            cancelled_action_ids: Vec::new(),
            reply: Reply::ThreadRetired,
            dropped_rule_count: 0,
        });
    }
    let record = ThreadRecord {
        retired: true,
        retired_at: Some(command.occurred_at.clone()),
        updated_at: command.occurred_at.clone(),
        ..current.clone()
    };
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    builder.emit(
        THREAD_RETIRED_EVENT,
        &current.thread_id,
        None,
        record.to_value(),
    )?;
    builder.queued_actions.push(release_worker_action(
        &command.command_id,
        &command.occurred_at,
        &current,
    ));
    builder.finish_as_decision(Reply::ThreadRetired)
}

pub(crate) fn apply_thread_event(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let record = ThreadRecord::from_value(event.payload.clone())
        .map_err(|error| CoreError::Thread(ThreadError::Message(MessageError::Value(error))))?;
    if event.stream != thread_stream(&record.thread_id) {
        return Err(CoreError::Thread(ThreadError::MalformedEventPayload));
    }
    let thread_id = record.thread_id.clone();
    let next = state.replace_thread(record, event.stream_position);
    if event.event_type == THREAD_REACTIVATED_EVENT {
        Ok(next.record_revived_at(&thread_id, &event.occurred_at))
    } else {
        Ok(next)
    }
}

pub(crate) struct EventInput<'a> {
    pub(crate) command_id: &'a str,
    pub(crate) event_id: &'a str,
    pub(crate) occurred_at: &'a str,
    pub(crate) event_type: &'a str,
}

pub(crate) fn thread_event(input: &EventInput<'_>, record: &ThreadRecord, position: u64) -> Event {
    Event {
        event_sequence: 0,
        event_id: input.event_id.to_string(),
        command_id: Some(input.command_id.to_string()),
        stream: thread_stream(&record.thread_id),
        stream_position: position,
        event_type: input.event_type.to_string(),
        occurred_at: input.occurred_at.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    }
}

fn validate_create_ids(command: &CreateThread) -> Result<(), CoreError> {
    if !id_within_limit(&command.command_id)
        || !id_within_limit(&command.thread_id)
        || !id_within_limit(&command.project_id)
    {
        return Err(CoreError::Thread(ThreadError::InvalidId));
    }
    Ok(())
}

pub(crate) fn validate_common_ids(command_id: &str, thread_id: &str) -> Result<(), CoreError> {
    if !id_within_limit(command_id) || !id_within_limit(thread_id) {
        return Err(CoreError::Thread(ThreadError::InvalidId));
    }
    Ok(())
}

pub(crate) fn validated_title(raw_title: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_title);
    let units = utf16_length(trimmed);
    if !(1..=THREAD_TITLE_MAX_CHARS).contains(&units) {
        return Err(CoreError::Thread(ThreadError::InvalidTitle {
            units,
            limit: THREAD_TITLE_MAX_CHARS,
        }));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn validate_model(raw_model: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_model);
    let units = utf16_length(trimmed);
    if !(1..=THREAD_MODEL_MAX_CHARS).contains(&units) {
        return Err(CoreError::Thread(ThreadError::InvalidModel {
            units,
            limit: THREAD_MODEL_MAX_CHARS,
        }));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn validate_provider_id_text(raw_provider: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_provider);
    if !is_valid_provider_id(trimmed) {
        return Err(CoreError::Thread(ThreadError::InvalidProvider));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn validate_provider_available(
    state: &DecisionState,
    provider_id: &str,
) -> Result<String, CoreError> {
    let provider = validate_provider_id_text(provider_id)?;
    match state.provider_record(&provider) {
        None => Err(CoreError::Thread(ThreadError::ProviderUnknown)),
        Some(record) if record.status == ProviderStatus::Disabled => {
            Err(CoreError::Thread(ThreadError::ProviderDisabled))
        }
        Some(_) => Ok(provider),
    }
}

pub(crate) fn validate_permission_mode(raw_mode: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_mode);
    if !PERMISSION_MODES.contains(&trimmed) {
        return Err(CoreError::Thread(ThreadError::InvalidPermissionMode));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn validate_work_style(raw_style: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_style);
    if !WORK_STYLES.contains(&trimmed) {
        return Err(CoreError::Thread(ThreadError::InvalidWorkStyle));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn require_active_project(
    state: &DecisionState,
    project_id: &str,
) -> Result<(), CoreError> {
    match state.project(project_id) {
        Some(project) if project.deleted_at.is_none() => Ok(()),
        _ => Err(CoreError::Thread(ThreadError::ProjectNotFound)),
    }
}

pub(crate) fn require_thread<'a>(
    state: &'a DecisionState,
    thread_id: &str,
) -> Result<&'a ThreadRecord, CoreError> {
    match state.thread(trim_white_space(thread_id)) {
        Some(record) if record.deleted_at.is_none() => Ok(record),
        _ => Err(CoreError::Thread(ThreadError::ThreadNotFound)),
    }
}

fn new_thread_record(
    command: &CreateThread,
    thread_id: String,
    project_id: String,
    title: String,
    provider: String,
) -> ThreadRecord {
    let model = trim_white_space(&command.model).to_string();
    let permission_mode = trim_white_space(&command.permission_mode).to_string();
    let work_style = trim_white_space(&command.work_style).to_string();
    ThreadRecord {
        thread_id,
        project_id,
        title,
        status: THREAD_STATUS_IDLE.to_string(),
        provider,
        model,
        permission_mode,
        work_style,
        retired: false,
        retired_at: None,
        created_at: command.occurred_at.clone(),
        updated_at: command.occurred_at.clone(),
        last_visited_at: None,
        deleted_at: None,
    }
}

pub(crate) fn thread_read_model_change(
    record: &ThreadRecord,
) -> Result<ReadModelChange, CoreError> {
    let record_text = to_text(record)
        .map_err(|error| CoreError::Thread(ThreadError::Message(MessageError::Write(error))))?;
    Ok(ReadModelChange::Put {
        kind: THREAD_RECORD_KIND.to_string(),
        key: record.thread_id.clone(),
        record_text,
        thread_id: None,
        place: None,
    })
}
