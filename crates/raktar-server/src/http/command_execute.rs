//! Execution of parsed command operations and response mapping.

use axum::response::Response;
use raktar_wire::ErrorTag;

use super::commands::{self, CommandOperation, SendMessageOperation};
use super::respond;
use super::state::HttpState;
use crate::command_task::{
    CommandError, CommandHandle, CommandReply, CreateThreadInput, ThreadCreateOutcome,
};
use crate::environment_parts;
use crate::thread_parts::thread_projection;

const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const READY_CHECK_UNAVAILABLE_EVENT: &str = "ready-check-unavailable";
const READY_CHECK_FAILED_EVENT: &str = "ready-check-request-failed";

pub(super) async fn execute_command(
    state: &HttpState,
    commands: CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    operation: CommandOperation,
) -> Response {
    match operation {
        CommandOperation::SaveServerSettings { display_name } => {
            let result = commands
                .save_server_settings(command_id, display_name.as_deref())
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::ResetServerSettings => {
            let result = commands.reset_server_settings(command_id).await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::SaveKeyboardBinding {
            binding,
            replaced_binding,
        } => {
            let result = commands
                .save_keyboard_binding(command_id, binding, replaced_binding)
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::ResetKeyboardBinding {
            default_binding,
            replaced_binding,
        } => {
            let result = commands
                .reset_keyboard_binding(command_id, default_binding, replaced_binding)
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::CreateProject {
            project_id,
            title,
            workspace_root,
            create_folder,
        } => {
            let result = commands
                .create_project(
                    command_id,
                    &project_id,
                    &title,
                    &workspace_root,
                    create_folder,
                )
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::CreateThread(operation) => {
            create_thread(state, &commands, id, name, command_id, operation).await
        }
        CommandOperation::SendMessage(operation) => {
            send_message(state, &commands, id, name, command_id, operation).await
        }
        CommandOperation::StopThread { thread_id } => {
            stop_thread(state, &commands, id, name, command_id, &thread_id).await
        }
        CommandOperation::EmergencyStop { thread_id, run_id } => {
            let result = commands
                .emergency_stop(command_id, &thread_id, run_id.as_deref())
                .await;
            run_command_result(state, id, name, command_id, result)
        }
        CommandOperation::SetThreadPermissionMode {
            thread_id,
            permission_mode,
        } => {
            let result = commands
                .set_thread_permission_mode(command_id, &thread_id, &permission_mode)
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::VisitThread {
            thread_id,
            visit_time,
        } => {
            let result = commands
                .visit_thread(command_id, &thread_id, &visit_time)
                .await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::MarkThreadUnread { thread_id } => {
            let result = commands.mark_thread_unread(command_id, &thread_id).await;
            command_reply_response(state, id, name, command_id, result)
        }
        CommandOperation::AnswerApprovalRequest {
            thread_id,
            request_id,
            decision,
        } => {
            let result = commands
                .answer_approval_request(command_id, &thread_id, &request_id, decision)
                .await;
            run_command_result(state, id, name, command_id, result)
        }
        CommandOperation::UpdateLocalAgentSettings(settings) => {
            update_local_agent_settings(state, &commands, id, name, command_id, settings).await
        }
        CommandOperation::CheckRequest { provider_id } => {
            check_request(state, &commands, id, name, command_id, provider_id).await
        }
    }
}

fn command_reply_response(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    command_id: &str,
    result: Result<CommandReply, CommandError>,
) -> Response {
    match result {
        Ok(reply) => commands::outcome_response(id, name, reply.outcome),
        Err(CommandError::Conflict) => commands::conflict_response(id, name),
        Err(error) => state.command_failed(error.tag(), command_id, id, name),
    }
}

async fn create_thread(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    operation: commands::CreateThreadOperation,
) -> Response {
    let input = CreateThreadInput {
        command_id,
        thread_id: operation.thread_id.as_deref(),
        project_id: &operation.project_id,
        title: &operation.title,
        provider: &operation.provider_id,
        model: &operation.model,
        permission_mode: &operation.permission_mode,
        work_style: &operation.work_style,
    };
    let result = match &operation.first_message {
        Some(message) => {
            commands
                .create_thread_with_first_message(
                    input,
                    message.message_id.as_deref(),
                    &message.text,
                )
                .await
        }
        None => commands.create_thread(input).await,
    };
    let reply = match result {
        Ok(reply) => reply,
        Err(CommandError::Conflict) => return commands::conflict_response(id, name),
        Err(error) => return state.command_failed(error.tag(), command_id, id, name),
    };
    let projection = match &reply.outcome {
        ThreadCreateOutcome::Accepted { thread_id, .. } => {
            match thread_projection(&commands.store_handle(), thread_id).await {
                Ok(projection) => projection,
                Err(error) => return state.failed(error.tag(), id, name),
            }
        }
        ThreadCreateOutcome::Rejected { .. } => None,
    };
    commands::thread_create_response(id, name, reply, projection)
}

async fn send_message(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    operation: SendMessageOperation,
) -> Response {
    let result = commands
        .send_message(
            command_id,
            &operation.thread_id,
            &operation.message_id,
            &operation.text,
            operation.delivery,
        )
        .await;
    run_command_result(state, id, name, command_id, result)
}

async fn stop_thread(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    thread_id: &str,
) -> Response {
    let result = commands.stop_thread(command_id, thread_id).await;
    run_command_result(state, id, name, command_id, result)
}

fn run_command_result(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    command_id: &str,
    result: Result<crate::command_task::RunCommandReply, CommandError>,
) -> Response {
    match result {
        Ok(reply) => commands::run_command_response(id, name, reply.outcome),
        Err(CommandError::Conflict) => commands::conflict_response(id, name),
        Err(error) => state.command_failed(error.tag(), command_id, id, name),
    }
}

async fn update_local_agent_settings(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    settings: raktar_messages::LocalAgentSettings,
) -> Response {
    let result = commands
        .save_local_agent_settings_with_cursor(command_id, settings)
        .await;
    match result {
        Ok((outcome, cursor)) => commands::settings_save_response(id, name, outcome, cursor),
        Err(CommandError::Conflict) => commands::conflict_response(id, name),
        Err(error) => state.command_failed(error.tag(), command_id, id, name),
    }
}

async fn check_request(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    provider_id: Option<String>,
) -> Response {
    match commands.stored_check_request(command_id).await {
        Ok(Some((reply_text, outcome_sequence))) => {
            return check_request_stored_response(
                state,
                id,
                name,
                command_id,
                outcome_sequence,
                &reply_text,
            );
        }
        Ok(None) => {}
        Err(CommandError::Conflict) => return commands::conflict_response(id, name),
        Err(error) => return state.command_failed(error.tag(), command_id, id, name),
    }
    run_check_request(state, commands, id, name, command_id, provider_id).await
}

async fn run_check_request(
    state: &HttpState,
    commands: &CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    provider_id: Option<String>,
) -> Response {
    let Some(ready_check) = state.ready_check_handle() else {
        return state.failed(READY_CHECK_UNAVAILABLE_EVENT, id, name);
    };
    if let Err(error) = ready_check.request_check(provider_id.as_deref()).await {
        if error.reason == UNKNOWN_PROVIDER_REASON {
            let payload =
                respond::reason_payload(ErrorTag::NotFound, &error.message, &error.reason);
            return respond::error_response(id, name, payload);
        }
        return state.failed(READY_CHECK_FAILED_EVENT, id, name);
    }
    let records = match environment_parts::provider_records(&commands.store_handle()).await {
        Ok(records) => records,
        Err(error) => return state.failed(error.tag(), id, name),
    };
    let reply_text = match serde_json::to_string(&records) {
        Ok(text) => text,
        Err(_) => return state.failed("provider-records-encode-failed", id, name),
    };
    let accepted_at = match state.clock.now() {
        Ok(time) => time.unix_seconds,
        Err(error) => return state.command_failed(error.tag(), command_id, id, name),
    };
    let stored = match commands
        .record_check_request(command_id, accepted_at, reply_text)
        .await
    {
        Ok(stored) => stored,
        Err(CommandError::Conflict) => return commands::conflict_response(id, name),
        Err(error) => return state.command_failed(error.tag(), command_id, id, name),
    };
    check_request_stored_response(state, id, name, command_id, stored.1, &stored.0)
}

fn check_request_stored_response(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    command_id: &str,
    outcome_sequence: i64,
    reply_text: &str,
) -> Response {
    let records = match serde_json::from_str(reply_text) {
        Ok(records) => records,
        Err(_) => {
            return state.command_failed("provider-records-decode-failed", command_id, id, name);
        }
    };
    commands::check_request_records_response(id, name, outcome_sequence, records)
}
