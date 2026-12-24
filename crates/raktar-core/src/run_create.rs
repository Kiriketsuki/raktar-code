use crate::run_actions::{new_attempt, new_queued_run, new_user_message_item};
use crate::run_state::{RunBuilder, item_ordinal, require_ids, require_new_user_message_id};
use crate::run_types::*;
use crate::text::{trim_white_space, utf16_length};
use crate::thread::{
    THREAD_CREATED_EVENT, require_active_project, validate_model, validate_permission_mode,
    validate_provider_available, validate_provider_id_text, validate_work_style, validated_title,
};
use crate::thread_visits::last_visit_before;
use crate::{CoreError, DecisionState};
use raktar_messages::{ActivityItemChanged, ActivityItemRecord, ThreadRecord, ToValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThreadWithFirstMessage {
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
    pub message_id: String,
    pub message_text: String,
    pub run_id: String,
    pub attempt_id: String,
    /// Set by the server when the activity item store already holds `message_id`.
    pub message_id_exists: bool,
}

pub fn decide_create_thread_with_first_message(
    state: &DecisionState,
    command: &CreateThreadWithFirstMessage,
) -> Result<RunDecision, CoreError> {
    let (thread_record, ids) = validate_first_message(state, command)?;
    let mut run = new_queued_run(
        ids.run_id.clone(),
        &thread_record,
        FIRST_RUN_ORDINAL,
        ids.message_id.clone(),
        ids.attempt_id.clone(),
        &command.occurred_at,
        None,
    );
    run.status = THREAD_STATUS_PREPARING.to_string();
    let attempt = new_attempt(ids.attempt_id.clone(), ids.run_id.clone());
    let item_ordinal = item_ordinal(FIRST_RUN_ORDINAL, FIRST_ITEM_NUMBER)?;
    let message = new_user_message_item(
        ids.message_id.clone(),
        &ids.thread_id,
        &ids.run_id,
        command.message_text.clone(),
        item_ordinal,
        &command.occurred_at,
    );
    let mut builder = RunBuilder::new(
        state,
        &command.command_id,
        &command.event_id,
        &command.occurred_at,
    );
    emit_first_message_created(&mut builder, &ids, &thread_record, &message, &run, &attempt)?;
    finish_first_message_reply(builder, ids)
}

struct FirstMessageIds {
    thread_id: String,
    message_id: String,
    run_id: String,
    attempt_id: String,
}

fn validate_first_message(
    state: &DecisionState,
    command: &CreateThreadWithFirstMessage,
) -> Result<(ThreadRecord, FirstMessageIds), CoreError> {
    require_ids(&[
        &command.command_id,
        &command.thread_id,
        &command.project_id,
        &command.message_id,
        &command.run_id,
        &command.attempt_id,
    ])?;
    let units = utf16_length(&command.message_text);
    if units > MESSAGE_TEXT_MAX_UTF16 {
        return Err(CoreError::Run(RunError::MessageTooLong {
            units,
            limit: MESSAGE_TEXT_MAX_UTF16,
        }));
    }
    validate_provider_id_text(&command.provider)?;
    validate_model(&command.model)?;
    validate_permission_mode(&command.permission_mode)?;
    validate_work_style(&command.work_style)?;
    let title = validated_title(&command.title)?;
    let project_id = trim_white_space(&command.project_id).to_string();
    let thread_id = trim_white_space(&command.thread_id).to_string();
    let message_id = trim_white_space(&command.message_id).to_string();
    let run_id = trim_white_space(&command.run_id).to_string();
    let attempt_id = trim_white_space(&command.attempt_id).to_string();
    require_active_project(state, &project_id)?;
    if state.thread(&thread_id).is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadExists));
    }
    if command.message_id_exists {
        return Err(CoreError::Run(RunError::MessageIdExists));
    }
    require_new_user_message_id(state, &message_id)?;
    let provider = validate_provider_available(state, &command.provider)?;
    let thread_record =
        first_message_thread_record(command, &thread_id, &project_id, title, provider)?;
    let ids = FirstMessageIds {
        thread_id,
        message_id,
        run_id,
        attempt_id,
    };
    Ok((thread_record, ids))
}

fn emit_first_message_created(
    builder: &mut RunBuilder<'_>,
    ids: &FirstMessageIds,
    thread_record: &ThreadRecord,
    message: &ActivityItemRecord,
    run: &raktar_messages::RunRecord,
    attempt: &raktar_messages::AttemptRecord,
) -> Result<(), CoreError> {
    builder.emit(
        THREAD_CREATED_EVENT,
        &ids.thread_id,
        None,
        thread_record.to_value(),
    )?;
    builder.emit(
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        ActivityItemChanged {
            item: message.clone(),
            continues_from: None,
        }
        .to_value(),
    )?;
    builder.emit(
        RUN_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        run.to_value(),
    )?;
    builder.emit(
        ATTEMPT_CREATED_EVENT,
        &ids.thread_id,
        Some(&ids.run_id),
        attempt.to_value(),
    )
}

fn finish_first_message_reply(
    builder: RunBuilder<'_>,
    ids: FirstMessageIds,
) -> Result<RunDecision, CoreError> {
    let thread = builder
        .state
        .thread(&ids.thread_id)
        .cloned()
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    let stored_run = builder
        .state
        .run(&ids.run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    let stored_attempt = builder
        .state
        .attempt(&ids.attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    builder.finish(RunReply::ThreadCreatedWithFirstMessage {
        thread: Box::new(thread),
        run: Box::new(stored_run),
        attempt: Box::new(stored_attempt),
    })
}

fn first_message_thread_record(
    command: &CreateThreadWithFirstMessage,
    thread_id: &str,
    project_id: &str,
    title: String,
    provider: String,
) -> Result<ThreadRecord, CoreError> {
    let last_visited_at = Some(last_visit_before(&command.occurred_at)?);
    Ok(ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: project_id.to_string(),
        title,
        status: THREAD_STATUS_IDLE.to_string(),
        provider,
        model: trim_white_space(&command.model).to_string(),
        permission_mode: trim_white_space(&command.permission_mode).to_string(),
        work_style: trim_white_space(&command.work_style).to_string(),
        retired: false,
        retired_at: None,
        created_at: command.occurred_at.clone(),
        updated_at: command.occurred_at.clone(),
        last_visited_at,
        deleted_at: None,
    })
}
