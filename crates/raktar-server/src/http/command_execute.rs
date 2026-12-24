//! Execution of parsed command operations and response mapping.

use axum::response::Response;
use raktar_wire::ErrorTag;

use super::check_in_flight::{
    CheckRequestOutcome, CheckRunGuard, CheckSlot, InFlightCheckRequests,
};
use super::commands::{self, CommandOperation, EditQueuedMessageOperation, SendMessageOperation};
use super::respond;
use super::state::HttpState;
use crate::command_task::{
    CommandError, CommandHandle, CommandReply, CreateThreadInput, RunCommandReply,
    ThreadCreateOutcome,
};
use crate::environment_parts;
use crate::thread_parts::thread_projection;

const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const READY_CHECK_UNAVAILABLE_EVENT: &str = "ready-check-unavailable";
const READY_CHECK_FAILED_EVENT: &str = "ready-check-request-failed";
const PROVIDER_RECORDS_ENCODE_FAILED: &str = "provider-records-encode-failed";
const PROVIDER_RECORDS_DECODE_FAILED: &str = "provider-records-decode-failed";
const UNEXPECTED_COMMAND_EVENT: &str = "internal-error";

struct CommandCall<'a> {
    state: &'a HttpState,
    commands: &'a CommandHandle,
    id: Option<String>,
    name: &'a str,
    command_id: &'a str,
}

impl CommandCall<'_> {
    fn reply(self, result: Result<CommandReply, CommandError>) -> Response {
        match result {
            Ok(reply) => commands::outcome_response(self.id, self.name, reply.outcome),
            Err(CommandError::Conflict) => commands::conflict_response(self.id, self.name),
            Err(error) => {
                self.state
                    .command_failed(error.tag(), self.command_id, self.id, self.name)
            }
        }
    }

    fn run_reply(self, result: Result<RunCommandReply, CommandError>) -> Response {
        match result {
            Ok(reply) => commands::run_command_response(self.id, self.name, reply.outcome),
            Err(CommandError::Conflict) => commands::conflict_response(self.id, self.name),
            Err(error) => {
                self.state
                    .command_failed(error.tag(), self.command_id, self.id, self.name)
            }
        }
    }
}

pub(super) async fn execute_command(
    state: &HttpState,
    commands: CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    operation: CommandOperation,
) -> Response {
    let call = CommandCall {
        state,
        commands: &commands,
        id,
        name,
        command_id,
    };
    match operation {
        CommandOperation::SaveServerSettings { .. }
        | CommandOperation::ResetServerSettings
        | CommandOperation::SaveKeyboardBinding { .. }
        | CommandOperation::ResetKeyboardBinding { .. }
        | CommandOperation::CreateProject { .. } => {
            dispatch_environment_command(call, operation).await
        }
        CommandOperation::CreateThread(_)
        | CommandOperation::SetThreadPermissionMode { .. }
        | CommandOperation::VisitThread { .. }
        | CommandOperation::MarkThreadUnread { .. }
        | CommandOperation::RenameThread { .. }
        | CommandOperation::DeleteThread { .. }
        | CommandOperation::RetireThread { .. } => dispatch_thread_command(call, operation).await,
        _ => dispatch_run_or_provider_command(call, operation).await,
    }
}

async fn dispatch_environment_command(call: CommandCall<'_>, op: CommandOperation) -> Response {
    use CommandOperation as Op;
    let commands = call.commands;
    let cid = call.command_id;
    let result = match op {
        Op::SaveServerSettings { display_name } => {
            commands
                .save_server_settings(cid, display_name.as_deref())
                .await
        }
        Op::ResetServerSettings => commands.reset_server_settings(cid).await,
        Op::SaveKeyboardBinding {
            binding,
            replaced_binding,
        } => {
            commands
                .save_keyboard_binding(cid, binding, replaced_binding)
                .await
        }
        Op::ResetKeyboardBinding {
            default_binding,
            replaced_binding,
        } => {
            commands
                .reset_keyboard_binding(cid, default_binding, replaced_binding)
                .await
        }
        Op::CreateProject {
            project_id,
            title,
            workspace_root,
            create_folder,
        } => {
            commands
                .create_project(cid, &project_id, &title, &workspace_root, create_folder)
                .await
        }
        _ => {
            return call
                .state
                .failed(UNEXPECTED_COMMAND_EVENT, call.id, call.name);
        }
    };
    call.reply(result)
}

async fn dispatch_thread_command(call: CommandCall<'_>, op: CommandOperation) -> Response {
    let result = match op {
        CommandOperation::CreateThread(operation) => return create_thread(call, operation).await,
        CommandOperation::SetThreadPermissionMode {
            thread_id,
            permission_mode,
        } => {
            call.commands
                .set_thread_permission_mode(call.command_id, &thread_id, &permission_mode)
                .await
        }
        CommandOperation::VisitThread {
            thread_id,
            visit_time,
        } => {
            call.commands
                .visit_thread(call.command_id, &thread_id, &visit_time)
                .await
        }
        CommandOperation::MarkThreadUnread { thread_id } => {
            call.commands
                .mark_thread_unread(call.command_id, &thread_id)
                .await
        }
        CommandOperation::RenameThread { thread_id, title } => {
            call.commands
                .rename_thread(call.command_id, &thread_id, &title)
                .await
        }
        CommandOperation::DeleteThread { thread_id } => {
            call.commands
                .delete_thread(call.command_id, &thread_id)
                .await
        }
        CommandOperation::RetireThread { thread_id } => {
            call.commands
                .retire_thread(call.command_id, &thread_id)
                .await
        }
        _ => {
            return call
                .state
                .failed(UNEXPECTED_COMMAND_EVENT, call.id, call.name);
        }
    };
    call.reply(result)
}

async fn dispatch_run_or_provider_command(call: CommandCall<'_>, op: CommandOperation) -> Response {
    match op {
        CommandOperation::SendMessage(operation) => send_message(call, operation).await,
        CommandOperation::EditQueuedMessage(operation) => {
            edit_queued_message(call, operation).await
        }
        CommandOperation::RemoveQueuedMessage { thread_id, run_id } => {
            let result = call
                .commands
                .remove_queued_message(call.command_id, &thread_id, &run_id)
                .await;
            call.run_reply(result)
        }
        CommandOperation::StopThread { thread_id } => {
            let result = call.commands.stop_thread(call.command_id, &thread_id).await;
            call.run_reply(result)
        }
        CommandOperation::EmergencyStop { thread_id, run_id } => {
            let result = call
                .commands
                .emergency_stop(call.command_id, &thread_id, run_id.as_deref())
                .await;
            call.run_reply(result)
        }
        CommandOperation::AnswerApprovalRequest {
            thread_id,
            request_id,
            decision,
        } => {
            let result = call
                .commands
                .answer_approval_request(call.command_id, &thread_id, &request_id, decision)
                .await;
            call.run_reply(result)
        }
        CommandOperation::UpdateLocalAgentSettings(settings) => {
            update_local_agent_settings(call, settings).await
        }
        CommandOperation::CheckRequest { provider_id } => check_request(call, provider_id).await,
        _ => call
            .state
            .failed(UNEXPECTED_COMMAND_EVENT, call.id, call.name),
    }
}

async fn create_thread(
    call: CommandCall<'_>,
    operation: commands::CreateThreadOperation,
) -> Response {
    let input = CreateThreadInput {
        command_id: call.command_id,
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
            call.commands
                .create_thread_with_first_message(
                    input,
                    message.message_id.as_deref(),
                    &message.text,
                )
                .await
        }
        None => call.commands.create_thread(input).await,
    };
    let reply = match result {
        Ok(reply) => reply,
        Err(CommandError::Conflict) => return commands::conflict_response(call.id, call.name),
        Err(error) => {
            return call
                .state
                .command_failed(error.tag(), call.command_id, call.id, call.name);
        }
    };
    let projection = match &reply.outcome {
        ThreadCreateOutcome::Accepted { thread_id, .. } => {
            match thread_projection(&call.commands.store_handle(), thread_id).await {
                Ok(projection) => projection,
                Err(error) => return call.state.failed(error.tag(), call.id, call.name),
            }
        }
        ThreadCreateOutcome::Rejected { .. } => None,
    };
    commands::thread_create_response(call.id, call.name, reply, projection)
}

async fn send_message(call: CommandCall<'_>, operation: SendMessageOperation) -> Response {
    let result = call
        .commands
        .send_message(
            call.command_id,
            &operation.thread_id,
            &operation.message_id,
            &operation.text,
            operation.delivery,
        )
        .await;
    call.run_reply(result)
}

async fn edit_queued_message(
    call: CommandCall<'_>,
    operation: EditQueuedMessageOperation,
) -> Response {
    let result = call
        .commands
        .edit_queued_message(
            call.command_id,
            &operation.thread_id,
            &operation.run_id,
            &operation.text,
        )
        .await;
    call.run_reply(result)
}

async fn update_local_agent_settings(
    call: CommandCall<'_>,
    settings: raktar_messages::LocalAgentSettings,
) -> Response {
    let result = call
        .commands
        .save_local_agent_settings_with_cursor(call.command_id, settings)
        .await;
    match result {
        Ok((outcome, cursor)) => {
            commands::settings_save_response(call.id, call.name, outcome, cursor)
        }
        Err(CommandError::Conflict) => commands::conflict_response(call.id, call.name),
        Err(error) => call
            .state
            .command_failed(error.tag(), call.command_id, call.id, call.name),
    }
}

async fn check_request(call: CommandCall<'_>, provider_id: Option<String>) -> Response {
    let outcome = match call.state.check_in_flight.claim(call.command_id) {
        CheckSlot::Leader { guard, waiter } => {
            spawn_check_request(
                call.state.clone(),
                call.commands.clone(),
                call.command_id.to_string(),
                provider_id,
                guard,
            );
            InFlightCheckRequests::wait(waiter).await
        }
        CheckSlot::Waiter(waiter) => InFlightCheckRequests::wait(waiter).await,
    };
    check_request_outcome_response(call.state, call.id, call.name, call.command_id, outcome)
}

fn spawn_check_request(
    state: HttpState,
    commands: CommandHandle,
    command_id: String,
    provider_id: Option<String>,
    guard: CheckRunGuard,
) {
    tokio::spawn(async move {
        let outcome = execute_check_request(&state, &commands, &command_id, provider_id).await;
        guard.finish(outcome);
    });
}

async fn execute_check_request(
    state: &HttpState,
    commands: &CommandHandle,
    command_id: &str,
    provider_id: Option<String>,
) -> CheckRequestOutcome {
    match commands.stored_check_request(command_id).await {
        Ok(Some((reply_text, outcome_sequence))) => {
            return CheckRequestOutcome::Stored {
                outcome_sequence,
                reply_text,
            };
        }
        Ok(None) => {}
        Err(CommandError::Conflict) => return CheckRequestOutcome::Conflict,
        Err(error) => {
            return CheckRequestOutcome::CommandFailed {
                error_tag: error.tag(),
            };
        }
    }
    run_check_request(state, commands, command_id, provider_id).await
}

async fn run_check_request(
    state: &HttpState,
    commands: &CommandHandle,
    command_id: &str,
    provider_id: Option<String>,
) -> CheckRequestOutcome {
    let Some(ready_check) = state.ready_check_handle() else {
        return CheckRequestOutcome::Failed {
            error_tag: READY_CHECK_UNAVAILABLE_EVENT,
        };
    };
    if let Err(error) = ready_check.request_check(provider_id.as_deref()).await {
        if error.reason == UNKNOWN_PROVIDER_REASON {
            return CheckRequestOutcome::UnknownProvider {
                message: error.message,
                reason: error.reason,
            };
        }
        return CheckRequestOutcome::Failed {
            error_tag: READY_CHECK_FAILED_EVENT,
        };
    }
    store_check_request(state, commands, command_id).await
}

async fn store_check_request(
    state: &HttpState,
    commands: &CommandHandle,
    command_id: &str,
) -> CheckRequestOutcome {
    let records = match environment_parts::provider_records(&commands.store_handle()).await {
        Ok(records) => records,
        Err(error) => {
            return CheckRequestOutcome::Failed {
                error_tag: error.tag(),
            };
        }
    };
    let reply_text = match serde_json::to_string(&records) {
        Ok(text) => text,
        Err(_) => {
            return CheckRequestOutcome::Failed {
                error_tag: PROVIDER_RECORDS_ENCODE_FAILED,
            };
        }
    };
    let accepted_at = match state.clock.now() {
        Ok(time) => time.unix_seconds,
        Err(error) => {
            return CheckRequestOutcome::CommandFailed {
                error_tag: error.tag(),
            };
        }
    };
    match commands
        .record_check_request(command_id, accepted_at, reply_text)
        .await
    {
        Ok((reply_text, outcome_sequence)) => CheckRequestOutcome::Stored {
            outcome_sequence,
            reply_text,
        },
        Err(CommandError::Conflict) => CheckRequestOutcome::Conflict,
        Err(error) => CheckRequestOutcome::CommandFailed {
            error_tag: error.tag(),
        },
    }
}

fn check_request_outcome_response(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    command_id: &str,
    outcome: CheckRequestOutcome,
) -> Response {
    match outcome {
        CheckRequestOutcome::Stored {
            outcome_sequence,
            reply_text,
        } => check_request_stored_response(
            state,
            id,
            name,
            command_id,
            outcome_sequence,
            &reply_text,
        ),
        CheckRequestOutcome::Conflict => commands::conflict_response(id, name),
        CheckRequestOutcome::UnknownProvider { message, reason } => {
            let payload = respond::reason_payload(ErrorTag::NotFound, &message, &reason);
            respond::error_response(id, name, payload)
        }
        CheckRequestOutcome::Failed { error_tag } => state.failed(error_tag, id, name),
        CheckRequestOutcome::CommandFailed { error_tag } => {
            state.command_failed(error_tag, command_id, id, name)
        }
    }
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
            return state.command_failed(PROVIDER_RECORDS_DECODE_FAILED, command_id, id, name);
        }
    };
    commands::check_request_records_response(id, name, outcome_sequence, records)
}
