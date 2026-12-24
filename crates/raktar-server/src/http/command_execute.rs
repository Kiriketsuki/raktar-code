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
    CommandError, CommandHandle, CommandReply, CreateThreadInput, ThreadCreateOutcome,
};
use crate::environment_parts;
use crate::thread_parts::thread_projection;

const UNKNOWN_PROVIDER_REASON: &str = "unknown-provider";
const READY_CHECK_UNAVAILABLE_EVENT: &str = "ready-check-unavailable";
const READY_CHECK_FAILED_EVENT: &str = "ready-check-request-failed";
const PROVIDER_RECORDS_ENCODE_FAILED: &str = "provider-records-encode-failed";
const PROVIDER_RECORDS_DECODE_FAILED: &str = "provider-records-decode-failed";
const UNEXPECTED_COMMAND_ROUTE: &str = "unexpected-command-route";

struct CommandContext<'a> {
    state: &'a HttpState,
    commands: &'a CommandHandle,
    id: Option<String>,
    name: &'a str,
    command_id: &'a str,
}

impl CommandContext<'_> {
    fn reply(self, result: Result<CommandReply, CommandError>) -> Response {
        command_reply_response(self.state, self.id, self.name, self.command_id, result)
    }

    fn run_reply(
        self,
        result: Result<crate::command_task::RunCommandReply, CommandError>,
    ) -> Response {
        run_command_result(self.state, self.id, self.name, self.command_id, result)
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
    use CommandOperation as Op;
    let ctx = CommandContext {
        state,
        commands: &commands,
        id,
        name,
        command_id,
    };
    match operation {
        Op::SaveServerSettings { .. }
        | Op::ResetServerSettings
        | Op::SaveKeyboardBinding { .. }
        | Op::ResetKeyboardBinding { .. }
        | Op::CreateProject { .. }
        | Op::UpdateLocalAgentSettings(_)
        | Op::CheckRequest { .. } => execute_environment_op(ctx, operation).await,
        Op::CreateThread(op) => create_thread(ctx, op).await,
        Op::SetThreadPermissionMode {
            thread_id,
            permission_mode,
        } => set_permission_mode(ctx, &thread_id, &permission_mode).await,
        Op::VisitThread {
            thread_id,
            visit_time,
        } => visit_thread(ctx, &thread_id, &visit_time).await,
        Op::MarkThreadUnread { thread_id } => {
            ctx.reply(commands.mark_thread_unread(command_id, &thread_id).await)
        }
        Op::SendMessage(_)
        | Op::EditQueuedMessage(_)
        | Op::RemoveQueuedMessage { .. }
        | Op::StopThread { .. }
        | Op::EmergencyStop { .. }
        | Op::AnswerApprovalRequest { .. } => execute_run_op(ctx, operation).await,
    }
}

async fn execute_run_op(ctx: CommandContext<'_>, operation: CommandOperation) -> Response {
    use CommandOperation as Op;
    match operation {
        Op::SendMessage(op) => send_message(ctx, op).await,
        Op::EditQueuedMessage(op) => edit_queued_message(ctx, op).await,
        Op::RemoveQueuedMessage { thread_id, run_id } => {
            remove_queued_message(ctx, &thread_id, &run_id).await
        }
        Op::StopThread { thread_id } => stop_thread(ctx, &thread_id).await,
        Op::EmergencyStop { thread_id, run_id } => {
            emergency_stop(ctx, &thread_id, run_id.as_deref()).await
        }
        Op::AnswerApprovalRequest {
            thread_id,
            request_id,
            decision,
        } => answer_approval(ctx, &thread_id, &request_id, decision).await,
        _ => ctx
            .state
            .command_failed(UNEXPECTED_COMMAND_ROUTE, ctx.command_id, ctx.id, ctx.name),
    }
}

async fn execute_environment_op(ctx: CommandContext<'_>, operation: CommandOperation) -> Response {
    use CommandOperation as Op;
    match operation {
        Op::SaveServerSettings { display_name } => save_server_settings(ctx, display_name).await,
        Op::ResetServerSettings => {
            let result = ctx.commands.reset_server_settings(ctx.command_id).await;
            ctx.reply(result)
        }
        Op::SaveKeyboardBinding {
            binding,
            replaced_binding,
        } => save_keyboard_binding(ctx, binding, replaced_binding).await,
        Op::ResetKeyboardBinding {
            default_binding,
            replaced_binding,
        } => reset_keyboard_binding(ctx, default_binding, replaced_binding).await,
        Op::CreateProject {
            project_id,
            title,
            workspace_root,
            create_folder,
        } => create_project(ctx, &project_id, &title, &workspace_root, create_folder).await,
        Op::UpdateLocalAgentSettings(settings) => update_local_agent_settings(ctx, settings).await,
        Op::CheckRequest { provider_id } => check_request(ctx, provider_id).await,
        _ => ctx
            .state
            .command_failed(UNEXPECTED_COMMAND_ROUTE, ctx.command_id, ctx.id, ctx.name),
    }
}

async fn save_server_settings(ctx: CommandContext<'_>, display_name: Option<String>) -> Response {
    let result = ctx
        .commands
        .save_server_settings(ctx.command_id, display_name.as_deref())
        .await;
    ctx.reply(result)
}

async fn save_keyboard_binding(
    ctx: CommandContext<'_>,
    binding: raktar_messages::KeyboardBindingRecord,
    replaced_binding: Option<raktar_messages::KeyboardBindingRecord>,
) -> Response {
    let result = ctx
        .commands
        .save_keyboard_binding(ctx.command_id, binding, replaced_binding)
        .await;
    ctx.reply(result)
}

async fn reset_keyboard_binding(
    ctx: CommandContext<'_>,
    default_binding: Option<raktar_messages::KeyboardBindingRecord>,
    replaced_binding: Option<raktar_messages::KeyboardBindingRecord>,
) -> Response {
    let result = ctx
        .commands
        .reset_keyboard_binding(ctx.command_id, default_binding, replaced_binding)
        .await;
    ctx.reply(result)
}

async fn create_project(
    ctx: CommandContext<'_>,
    project_id: &str,
    title: &str,
    workspace_root: &str,
    create_folder: bool,
) -> Response {
    let result = ctx
        .commands
        .create_project(
            ctx.command_id,
            project_id,
            title,
            workspace_root,
            create_folder,
        )
        .await;
    ctx.reply(result)
}

async fn set_permission_mode(
    ctx: CommandContext<'_>,
    thread_id: &str,
    permission_mode: &str,
) -> Response {
    let result = ctx
        .commands
        .set_thread_permission_mode(ctx.command_id, thread_id, permission_mode)
        .await;
    ctx.reply(result)
}

async fn visit_thread(ctx: CommandContext<'_>, thread_id: &str, visit_time: &str) -> Response {
    let result = ctx
        .commands
        .visit_thread(ctx.command_id, thread_id, visit_time)
        .await;
    ctx.reply(result)
}

async fn emergency_stop(
    ctx: CommandContext<'_>,
    thread_id: &str,
    run_id: Option<&str>,
) -> Response {
    let result = ctx
        .commands
        .emergency_stop(ctx.command_id, thread_id, run_id)
        .await;
    ctx.run_reply(result)
}

async fn answer_approval(
    ctx: CommandContext<'_>,
    thread_id: &str,
    request_id: &str,
    decision: raktar_core::ApprovalDecision,
) -> Response {
    let result = ctx
        .commands
        .answer_approval_request(ctx.command_id, thread_id, request_id, decision)
        .await;
    ctx.run_reply(result)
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
    ctx: CommandContext<'_>,
    operation: commands::CreateThreadOperation,
) -> Response {
    let input = CreateThreadInput {
        command_id: ctx.command_id,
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
            ctx.commands
                .create_thread_with_first_message(
                    input,
                    message.message_id.as_deref(),
                    &message.text,
                )
                .await
        }
        None => ctx.commands.create_thread(input).await,
    };
    let reply = match result {
        Ok(reply) => reply,
        Err(CommandError::Conflict) => return commands::conflict_response(ctx.id, ctx.name),
        Err(error) => {
            return ctx
                .state
                .command_failed(error.tag(), ctx.command_id, ctx.id, ctx.name);
        }
    };
    let projection = match &reply.outcome {
        ThreadCreateOutcome::Accepted { thread_id, .. } => {
            match thread_projection(&ctx.commands.store_handle(), thread_id).await {
                Ok(projection) => projection,
                Err(error) => return ctx.state.failed(error.tag(), ctx.id, ctx.name),
            }
        }
        ThreadCreateOutcome::Rejected { .. } => None,
    };
    commands::thread_create_response(ctx.id, ctx.name, reply, projection)
}

async fn send_message(ctx: CommandContext<'_>, operation: SendMessageOperation) -> Response {
    let result = ctx
        .commands
        .send_message(
            ctx.command_id,
            &operation.thread_id,
            &operation.message_id,
            &operation.text,
            operation.delivery,
        )
        .await;
    ctx.run_reply(result)
}

async fn edit_queued_message(
    ctx: CommandContext<'_>,
    operation: EditQueuedMessageOperation,
) -> Response {
    let result = ctx
        .commands
        .edit_queued_message(
            ctx.command_id,
            &operation.thread_id,
            &operation.run_id,
            &operation.text,
        )
        .await;
    ctx.run_reply(result)
}

async fn remove_queued_message(ctx: CommandContext<'_>, thread_id: &str, run_id: &str) -> Response {
    let result = ctx
        .commands
        .remove_queued_message(ctx.command_id, thread_id, run_id)
        .await;
    ctx.run_reply(result)
}

async fn stop_thread(ctx: CommandContext<'_>, thread_id: &str) -> Response {
    let result = ctx.commands.stop_thread(ctx.command_id, thread_id).await;
    ctx.run_reply(result)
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
    ctx: CommandContext<'_>,
    settings: raktar_messages::LocalAgentSettings,
) -> Response {
    let result = ctx
        .commands
        .save_local_agent_settings_with_cursor(ctx.command_id, settings)
        .await;
    match result {
        Ok((outcome, cursor)) => {
            commands::settings_save_response(ctx.id, ctx.name, outcome, cursor)
        }
        Err(CommandError::Conflict) => commands::conflict_response(ctx.id, ctx.name),
        Err(error) => ctx
            .state
            .command_failed(error.tag(), ctx.command_id, ctx.id, ctx.name),
    }
}

async fn check_request(ctx: CommandContext<'_>, provider_id: Option<String>) -> Response {
    let outcome = match ctx.state.check_in_flight.claim(ctx.command_id) {
        CheckSlot::Leader { guard, waiter } => {
            spawn_check_request(
                ctx.state.clone(),
                ctx.commands.clone(),
                ctx.command_id.to_string(),
                provider_id,
                guard,
            );
            InFlightCheckRequests::wait(waiter).await
        }
        CheckSlot::Waiter(waiter) => InFlightCheckRequests::wait(waiter).await,
    };
    check_request_outcome_response(ctx.state, ctx.id, ctx.name, ctx.command_id, outcome)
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
