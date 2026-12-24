use raktar_core::binding_rules::{ResetBindingRule, SaveBindingRule};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_PENDING,
    ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_STATUS_WAITING, Command as CoreCommand, CoreError,
    CreateThread, DecisionState, DeleteThread, MarkThreadUnread, RUN_ORDINAL_STRIDE, RenameThread,
    ResetServerSettings, RetireThread, RunError, SaveServerSettings, SetThreadPermissionMode,
    VisitThread, decide, read_activity_item_record, rebuild_with_item_places_and_stream_positions,
    trim_white_space,
};
use raktar_messages::ActivityItemRecord;
#[cfg(feature = "test-support")]
use raktar_store::{ActionRecord, CommitResult};
use raktar_store::{EventFilter, Store};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use super::super::logging::COMPONENT;
use super::super::provider_worker::ProviderInput;
use super::super::store_task::{StoreHandle, StoreTaskError};
use super::super::thread_parts::THREAD_ROW_READ_BATCH;
use super::super::timestamp::ServerTime;
use super::ENVIRONMENT_STREAM_PREFIX;
use super::commit::{commit_decision, rejection_for_core, submit_rejection};
use super::run_commands::RunCommandRequest;
use super::system::{CommandContext, CommandMessage};
use super::types::{
    CommandError, CommandPayload, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError, FollowUpOutcome, FollowUpResult, Rejection, RunCommandReply,
};
use super::{FOLLOW_UP_FAILED_TAG, FOLLOW_UP_UNREADABLE_TAG};

pub(super) fn rebuild_decision_state(store: &Store) -> Result<DecisionState, CommandSystemError> {
    let stored_events = store
        .read_events_excluding_type(&EventFilter::default(), ACTIVITY_ITEM_CHANGED_EVENT)
        .map_err(CommandSystemError::Store)?;
    let event_texts: Vec<String> = stored_events
        .into_iter()
        .map(|event| event.payload)
        .collect();
    let excluded_positions: Vec<(String, u64)> = store
        .read_max_stream_positions(ACTIVITY_ITEM_CHANGED_EVENT)
        .map_err(CommandSystemError::Store)?
        .into_iter()
        .map(|entry| (entry.stream, entry.stream_position))
        .collect();
    let stride = i64::try_from(RUN_ORDINAL_STRIDE)
        .map_err(|_| CommandSystemError::Replay(CoreError::Run(RunError::OrdinalOverflow)))?;
    let item_places: Vec<(String, u64)> = store
        .read_max_places_by_thread(ACTIVITY_ITEM_RECORD_KIND, stride)
        .map_err(CommandSystemError::Store)?
        .into_iter()
        .map(|entry| (entry.thread_id, entry.place))
        .collect();
    rebuild_with_item_places_and_stream_positions(&event_texts, &item_places, &excluded_positions)
        .map_err(CommandSystemError::Replay)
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
            biased;
            result = &mut shutdown => {
                if result.is_err() {
                    // A dropped shutdown sender stops the task the same way.
                    tracing::debug!(
                        component = COMPONENT,
                        event = "shutdown_sender_dropped",
                        message = "shutdown sender dropped"
                    );
                }
                super::shutdown_approvals::cancel_pending_requests(&state, &context).await;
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
            handle_submit_message(state, context, request, reply).await
        }
        CommandMessage::FollowUpResult { result, reply } => {
            Ok(handle_follow_up_result(state, result, reply))
        }
        #[cfg(feature = "test-support")]
        CommandMessage::CommitTestActions {
            command_id,
            thread_id,
            actions,
            reply,
        } => {
            handle_test_action_commit(context, command_id, thread_id, actions, reply).await;
            Ok(state)
        }
        #[cfg(feature = "test-support")]
        CommandMessage::SeedTestTurn {
            thread_id,
            run_id,
            attempt_id,
            reply,
        } => {
            let previous = state.clone();
            match super::test_turn::seed_test_turn(state, &thread_id, &run_id, &attempt_id) {
                Ok(next) => {
                    let _ = reply.send(Ok(()));
                    Ok(next)
                }
                Err(_) => {
                    let _ = reply.send(Err(CommandError::TaskClosed));
                    Ok(previous)
                }
            }
        }
        #[cfg(feature = "test-support")]
        CommandMessage::SeedTestUnavailableRequest {
            thread_id,
            request_id,
            reply,
        } => {
            let previous = state.clone();
            match super::test_turn::seed_test_unavailable_request(state, &thread_id, &request_id) {
                Ok(next) => {
                    let _ = reply.send(Ok(()));
                    Ok(next)
                }
                Err(_) => {
                    let _ = reply.send(Err(CommandError::TaskClosed));
                    Ok(previous)
                }
            }
        }
        #[cfg(feature = "test-support")]
        CommandMessage::FinishTestTurn {
            run_id,
            attempt_id,
            reply,
        } => {
            let previous = state.clone();
            match super::test_turn::finish_test_turn(state, &run_id, &attempt_id) {
                Ok(next) => {
                    let _ = reply.send(Ok(()));
                    Ok(next)
                }
                Err(_) => {
                    let _ = reply.send(Err(CommandError::TaskClosed));
                    Ok(previous)
                }
            }
        }
        CommandMessage::SaveLocalAgentSettings {
            command_id,
            provider_id,
            settings,
            reply,
        } => {
            handle_local_agent_settings_save(
                state,
                context,
                command_id,
                provider_id,
                settings,
                reply,
            )
            .await
        }
        CommandMessage::RecordProviderCheck { input, reply } => {
            handle_record_provider_check(state, context, input, reply).await
        }
        CommandMessage::RecordStartupReport { report, reply } => {
            handle_record_startup_report(state, context, report, reply).await
        }
        CommandMessage::SubmitRun { request, reply } => {
            handle_submit_run(state, context, request, reply).await
        }
        CommandMessage::ProviderInput { input, reply } => {
            handle_provider_input(state, context, input, reply).await
        }
        CommandMessage::DecisionState { reply } => Ok(handle_decision_state(state, reply)),
    }
}

async fn handle_submit_run(
    state: DecisionState,
    context: &CommandContext,
    request: RunCommandRequest,
    reply: oneshot::Sender<Result<RunCommandReply, CommandError>>,
) -> Result<DecisionState, CommandTaskError> {
    let (next, result) = super::run_commands::handle_run_command(state, context, request).await?;
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "run_command_reply_dropped",
            message = "run command reply receiver dropped"
        );
    }
    Ok(next)
}

async fn handle_provider_input(
    state: DecisionState,
    context: &CommandContext,
    input: ProviderInput,
    reply: oneshot::Sender<super::ProviderInputReply>,
) -> Result<DecisionState, CommandTaskError> {
    let (next, reply_value) =
        super::provider_inputs::handle_provider_input(state, context, input).await?;
    if reply.send(reply_value).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "provider_input_reply_dropped",
            message = "provider input reply receiver dropped"
        );
    }
    Ok(next)
}

async fn handle_local_agent_settings_save(
    state: DecisionState,
    context: &CommandContext,
    command_id: String,
    provider_id: String,
    settings: raktar_messages::LocalAgentSettings,
    reply: oneshot::Sender<Result<(super::types::SettingsSaveOutcome, Option<i64>), CommandError>>,
) -> Result<DecisionState, CommandTaskError> {
    let (next_state, result) = super::provider::save_local_agent_settings(
        state,
        context,
        command_id,
        provider_id,
        settings,
    )
    .await?;
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "local_agent_settings_reply_dropped",
            message = "local agent settings reply receiver dropped"
        );
    }
    Ok(next_state)
}

async fn handle_record_provider_check(
    state: DecisionState,
    context: &CommandContext,
    input: raktar_core::RecordProviderCheck,
    reply: oneshot::Sender<Result<raktar_messages::ProviderRecord, CommandError>>,
) -> Result<DecisionState, CommandTaskError> {
    let (next_state, result) =
        super::provider::record_provider_check(state, context, input).await?;
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "provider_record_reply_dropped",
            message = "provider record reply receiver dropped"
        );
    }
    Ok(next_state)
}

async fn handle_record_startup_report(
    state: DecisionState,
    context: &CommandContext,
    report: raktar_core::StartupReportRecord,
    reply: oneshot::Sender<Result<raktar_core::StartupReportRecord, CommandError>>,
) -> Result<DecisionState, CommandTaskError> {
    let (next_state, result) =
        super::startup_report::record_startup_report(state, context, report).await?;
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "startup_report_reply_dropped",
            message = "startup report reply receiver dropped"
        );
    }
    Ok(next_state)
}

async fn handle_submit_message(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
    reply: oneshot::Sender<Result<CommandReply, CommandError>>,
) -> Result<DecisionState, CommandTaskError> {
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

fn handle_follow_up_result(
    state: DecisionState,
    result: FollowUpResult,
    reply: oneshot::Sender<()>,
) -> DecisionState {
    // Domain handling for follow-up results arrives in build step 4.
    log_follow_up_result(&result);
    if reply.send(()).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "follow_up_result_reply_dropped",
            message = "follow-up result reply receiver dropped"
        );
    }
    state
}

#[cfg(feature = "test-support")]
async fn handle_test_action_commit(
    context: &CommandContext,
    command_id: String,
    thread_id: String,
    actions: Vec<ActionRecord>,
    reply: oneshot::Sender<Result<CommitResult, CommandError>>,
) {
    let result =
        super::commit::commit_test_action_batch(context, command_id, thread_id, actions).await;
    if reply.send(result).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "test_action_commit_reply_dropped",
            message = "test action commit reply receiver dropped"
        );
    }
}

fn handle_decision_state(
    state: DecisionState,
    reply: oneshot::Sender<DecisionState>,
) -> DecisionState {
    let snapshot = state.clone();
    if reply.send(snapshot).is_err() {
        // The requester may have dropped its reply channel before the snapshot.
        tracing::debug!(
            component = COMPONENT,
            event = "state_reply_dropped",
            message = "reply receiver dropped"
        );
    }
    state
}

async fn handle_submit(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let time = match context.clock.now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    if let CommandPayload::CreateThread {
        first_message: Some(first_message),
        ..
    } = &request.payload
    {
        let first_message = first_message.clone();
        return super::thread_first_message::handle_create_thread_with_first_message(
            state,
            context,
            request,
            &first_message,
            &time,
        )
        .await;
    }
    let open_items = match load_delete_open_items(&state, context, &request).await {
        Ok(items) => items,
        Err(error) => return Ok((state, Err(CommandError::Store(error)))),
    };
    let command = match build_core_command(&state, &request, &time, open_items) {
        Ok(command) => command,
        Err(rejection) => {
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            return Ok(result);
        }
    };
    match decide(&state, &command) {
        Ok(decision) => commit_decision(state, context, &request, decision, &time).await,
        Err(error) => {
            let rejection = rejection_for_core(&error);
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            Ok(result)
        }
    }
}

fn log_follow_up_result(result: &FollowUpResult) {
    match &result.outcome {
        FollowUpOutcome::Failed(_) => tracing::warn!(
            component = COMPONENT,
            event = "follow_up_result_failed",
            action_id = result.action_id.as_str(),
            action_kind = result.kind.as_str(),
            error_tag = FOLLOW_UP_FAILED_TAG,
            message = "follow-up action failed"
        ),
        FollowUpOutcome::Unreadable(_) => tracing::warn!(
            component = COMPONENT,
            event = "follow_up_result_unreadable",
            action_id = result.action_id.as_str(),
            action_kind = result.kind.as_str(),
            error_tag = FOLLOW_UP_UNREADABLE_TAG,
            message = "follow-up action kind is not readable"
        ),
        other => tracing::debug!(
            component = COMPONENT,
            event = "follow_up_result_received",
            action_id = result.action_id.as_str(),
            thread_id = result.thread_id.as_str(),
            action_kind = result.kind.as_str(),
            outcome = follow_up_outcome_tag(other),
            message = "follow-up result accepted as a command input"
        ),
    }
}

fn follow_up_outcome_tag(outcome: &FollowUpOutcome) -> &'static str {
    match outcome {
        FollowUpOutcome::Succeeded => "succeeded",
        FollowUpOutcome::Failed(_) => "failed",
        FollowUpOutcome::Cancelled(_) => "cancelled",
        FollowUpOutcome::Unreadable(_) => "unreadable",
    }
}

async fn load_delete_open_items(
    state: &DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
) -> Result<Vec<ActivityItemRecord>, StoreTaskError> {
    if !matches!(request.payload, CommandPayload::DeleteThread) {
        return Ok(Vec::new());
    }
    let thread_id = trim_white_space(&request.target);
    if !state
        .thread(thread_id)
        .is_some_and(|thread| thread.deleted_at.is_none())
    {
        return Ok(Vec::new());
    }
    read_thread_open_items(&context.store, thread_id).await
}

async fn read_thread_open_items(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Vec<ActivityItemRecord>, StoreTaskError> {
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = batch as usize;
    let mut items = Vec::new();
    let mut below_place: Option<i64> = None;
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                below_place,
                batch,
            )
            .await?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            collect_open_item(&row.record_text, &mut items);
        }
        if row_count < batch_len {
            break;
        }
        let Some(place) = last_place else {
            break;
        };
        below_place = Some(place);
    }
    Ok(items)
}

fn collect_open_item(record_text: &str, items: &mut Vec<ActivityItemRecord>) {
    match read_activity_item_record(record_text) {
        Ok(item)
            if matches!(
                item.status.as_str(),
                ACTIVITY_ITEM_STATUS_PENDING
                    | ACTIVITY_ITEM_STATUS_RUNNING
                    | ACTIVITY_ITEM_STATUS_WAITING
            ) =>
        {
            items.push(item);
        }
        Ok(_) => {}
        Err(_) => tracing::warn!(
            component = COMPONENT,
            event = "delete_open_item_unreadable",
            message = "an activity item row could not be read before thread delete"
        ),
    }
}

fn build_core_command(
    state: &DecisionState,
    request: &CommandRequest,
    time: &ServerTime,
    open_items: Vec<ActivityItemRecord>,
) -> Result<CoreCommand, Rejection> {
    if let CommandPayload::CreateProject {
        title,
        workspace_root,
        create_folder,
    } = &request.payload
    {
        return super::project_create::build_create_project_command(
            state,
            request,
            title,
            workspace_root,
            *create_folder,
            Uuid::new_v4().to_string(),
            time.timestamp.clone(),
        );
    }
    let ids = CoreCommandIds {
        command_id: request.command_id.clone(),
        event_id: Uuid::new_v4().to_string(),
        stream: environment_stream(&request.target),
        occurred_at: time.timestamp.clone(),
    };
    build_payload_command(&ids, request, open_items)
}

fn build_payload_command(
    ids: &CoreCommandIds,
    request: &CommandRequest,
    open_items: Vec<ActivityItemRecord>,
) -> Result<CoreCommand, Rejection> {
    match &request.payload {
        CommandPayload::CreateThread { .. } => ids.create_thread(request),
        CommandPayload::RenameThread { title } => Ok(ids.rename_thread(&request.target, title)),
        CommandPayload::SetThreadPermissionMode { permission_mode } => {
            Ok(ids.set_thread_permission_mode(&request.target, permission_mode))
        }
        CommandPayload::VisitThread { visit_time } => {
            Ok(ids.visit_thread(&request.target, visit_time))
        }
        CommandPayload::MarkThreadUnread => Ok(ids.mark_thread_unread(&request.target)),
        CommandPayload::DeleteThread => Ok(ids.delete_thread(&request.target, open_items)),
        CommandPayload::RetireThread => Ok(ids.retire_thread(&request.target)),
        CommandPayload::SaveServerSettings { display_name } => {
            Ok(ids.save_server_settings(display_name))
        }
        CommandPayload::ResetServerSettings => Ok(ids.reset_server_settings()),
        CommandPayload::SaveBindingRule {
            binding,
            replaced_binding,
        } => Ok(ids.save_binding_rule(binding.clone(), replaced_binding.clone())),
        CommandPayload::ResetBindingRule {
            default_binding,
            replaced_binding,
        } => Ok(ids.reset_binding_rule(default_binding.clone(), replaced_binding.clone())),
        CommandPayload::CreateProject { .. } => Err(Rejection::new(
            super::CORE_REJECTION_TAG,
            super::DEFAULT_REJECTION_MESSAGE,
        )),
    }
}

struct CoreCommandIds {
    command_id: String,
    event_id: String,
    stream: String,
    occurred_at: String,
}

impl CoreCommandIds {
    fn create_thread(&self, request: &CommandRequest) -> Result<CoreCommand, Rejection> {
        let CommandPayload::CreateThread {
            project_id,
            title,
            provider,
            model,
            permission_mode,
            work_style,
            first_message: _,
        } = &request.payload
        else {
            return Err(Rejection::new(
                super::CORE_REJECTION_TAG,
                super::DEFAULT_REJECTION_MESSAGE,
            ));
        };
        Ok(CoreCommand::CreateThread(CreateThread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: request.target.clone(),
            project_id: project_id.clone(),
            title: title.clone(),
            provider: provider.clone(),
            model: model.clone(),
            permission_mode: permission_mode.clone(),
            work_style: work_style.clone(),
        }))
    }

    fn rename_thread(&self, thread_id: &str, title: &str) -> CoreCommand {
        CoreCommand::RenameThread(RenameThread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
            title: title.to_string(),
        })
    }

    fn visit_thread(&self, thread_id: &str, visit_time: &str) -> CoreCommand {
        CoreCommand::VisitThread(VisitThread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
            visit_time: visit_time.to_string(),
        })
    }

    fn mark_thread_unread(&self, thread_id: &str) -> CoreCommand {
        CoreCommand::MarkThreadUnread(MarkThreadUnread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
        })
    }

    fn delete_thread(&self, thread_id: &str, open_items: Vec<ActivityItemRecord>) -> CoreCommand {
        CoreCommand::DeleteThread(DeleteThread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
            open_items,
        })
    }

    fn set_thread_permission_mode(&self, thread_id: &str, permission_mode: &str) -> CoreCommand {
        CoreCommand::SetThreadPermissionMode(SetThreadPermissionMode {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
            permission_mode: permission_mode.to_string(),
        })
    }

    fn retire_thread(&self, thread_id: &str) -> CoreCommand {
        CoreCommand::RetireThread(RetireThread {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            occurred_at: self.occurred_at.clone(),
            thread_id: thread_id.to_string(),
        })
    }

    fn save_server_settings(&self, display_name: &Option<String>) -> CoreCommand {
        CoreCommand::SaveServerSettings(SaveServerSettings {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            stream: self.stream.clone(),
            occurred_at: self.occurred_at.clone(),
            display_name: display_name.clone(),
        })
    }

    fn reset_server_settings(&self) -> CoreCommand {
        CoreCommand::ResetServerSettings(ResetServerSettings {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            stream: self.stream.clone(),
            occurred_at: self.occurred_at.clone(),
        })
    }

    fn save_binding_rule(
        &self,
        binding: raktar_core::binding_rules::BindingRule,
        replaced_binding: Option<raktar_core::binding_rules::BindingRule>,
    ) -> CoreCommand {
        CoreCommand::SaveBindingRule(SaveBindingRule {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            stream: self.stream.clone(),
            occurred_at: self.occurred_at.clone(),
            binding,
            replaced_binding,
        })
    }

    fn reset_binding_rule(
        &self,
        default_binding: raktar_core::binding_rules::BindingRule,
        replaced_binding: raktar_core::binding_rules::BindingRule,
    ) -> CoreCommand {
        CoreCommand::ResetBindingRule(ResetBindingRule {
            command_id: self.command_id.clone(),
            event_id: self.event_id.clone(),
            stream: self.stream.clone(),
            occurred_at: self.occurred_at.clone(),
            default_binding,
            replaced_binding,
        })
    }
}

pub(super) fn environment_stream(target: &str) -> String {
    format!("{ENVIRONMENT_STREAM_PREFIX}{target}")
}
