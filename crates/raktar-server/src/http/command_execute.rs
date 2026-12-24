//! Execution of parsed command operations and response mapping.

use axum::response::Response;
use raktar_core::binding_rules::BindingRule;
use raktar_messages::ApprovalDecision;
use raktar_wire::ErrorTag;

use super::check_in_flight::{
    CheckRequestOutcome, CheckRunGuard, CheckSlot, InFlightCheckRequests,
};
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
const PROVIDER_RECORDS_ENCODE_FAILED: &str = "provider-records-encode-failed";
const PROVIDER_RECORDS_DECODE_FAILED: &str = "provider-records-decode-failed";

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

    async fn save_settings(self, display_name: Option<String>) -> Response {
        let result = self
            .commands
            .save_server_settings(self.command_id, display_name.as_deref())
            .await;
        self.reply(result)
    }

    async fn reset_settings(self) -> Response {
        let result = self.commands.reset_server_settings(self.command_id).await;
        self.reply(result)
    }

    async fn save_binding(self, binding: BindingRule, replaced: Option<BindingRule>) -> Response {
        let result = self
            .commands
            .save_keyboard_binding(self.command_id, binding, replaced)
            .await;
        self.reply(result)
    }

    async fn reset_binding(self, default: BindingRule, replaced: BindingRule) -> Response {
        let result = self
            .commands
            .reset_keyboard_binding(self.command_id, default, replaced)
            .await;
        self.reply(result)
    }

    async fn create_project(
        self,
        project_id: String,
        title: String,
        workspace_root: String,
        create_folder: bool,
    ) -> Response {
        let result = self
            .commands
            .create_project(
                self.command_id,
                &project_id,
                &title,
                &workspace_root,
                create_folder,
            )
            .await;
        self.reply(result)
    }

    async fn create_thread(self, op: commands::CreateThreadOperation) -> Response {
        create_thread(
            self.state,
            self.commands,
            self.id,
            self.name,
            self.command_id,
            op,
        )
        .await
    }

    async fn send_message(self, op: SendMessageOperation) -> Response {
        send_message(
            self.state,
            self.commands,
            self.id,
            self.name,
            self.command_id,
            op,
        )
        .await
    }

    async fn stop_thread(self, thread_id: &str) -> Response {
        stop_thread(
            self.state,
            self.commands,
            self.id,
            self.name,
            self.command_id,
            thread_id,
        )
        .await
    }

    async fn emergency_stop(self, thread_id: String, run_id: Option<String>) -> Response {
        let result = self
            .commands
            .emergency_stop(self.command_id, &thread_id, run_id.as_deref())
            .await;
        self.run_reply(result)
    }

    async fn set_permission(self, thread_id: String, permission_mode: String) -> Response {
        let result = self
            .commands
            .set_thread_permission_mode(self.command_id, &thread_id, &permission_mode)
            .await;
        self.reply(result)
    }

    async fn visit_thread(self, thread_id: String, visit_time: String) -> Response {
        let result = self
            .commands
            .visit_thread(self.command_id, &thread_id, &visit_time)
            .await;
        self.reply(result)
    }

    async fn mark_unread(self, thread_id: String) -> Response {
        let result = self
            .commands
            .mark_thread_unread(self.command_id, &thread_id)
            .await;
        self.reply(result)
    }

    async fn rename(self, thread_id: String, title: String) -> Response {
        let result = self
            .commands
            .rename_thread(self.command_id, &thread_id, &title)
            .await;
        self.reply(result)
    }

    async fn delete(self, thread_id: String) -> Response {
        let result = self
            .commands
            .delete_thread(self.command_id, &thread_id)
            .await;
        self.reply(result)
    }

    async fn retire(self, thread_id: String) -> Response {
        let result = self
            .commands
            .retire_thread(self.command_id, &thread_id)
            .await;
        self.reply(result)
    }

    async fn answer_approval(
        self,
        thread_id: String,
        request_id: String,
        decision: ApprovalDecision,
    ) -> Response {
        let result = self
            .commands
            .answer_approval_request(self.command_id, &thread_id, &request_id, decision)
            .await;
        self.run_reply(result)
    }

    async fn update_local_agent(self, settings: raktar_messages::LocalAgentSettings) -> Response {
        update_local_agent_settings(
            self.state,
            self.commands,
            self.id,
            self.name,
            self.command_id,
            settings,
        )
        .await
    }

    async fn check_request(self, provider_id: Option<String>) -> Response {
        check_request(
            self.state,
            self.commands,
            self.id,
            self.name,
            self.command_id,
            provider_id,
        )
        .await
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
    let ctx = CommandContext {
        state,
        commands: &commands,
        id,
        name,
        command_id,
    };
    dispatch_command(ctx, operation).await
}

async fn dispatch_command(ctx: CommandContext<'_>, op: CommandOperation) -> Response {
    use CommandOperation as Op;
    match op {
        Op::SaveServerSettings { display_name } => ctx.save_settings(display_name).await,
        Op::ResetServerSettings => ctx.reset_settings().await,
        Op::SaveKeyboardBinding {
            binding,
            replaced_binding,
        } => ctx.save_binding(binding, replaced_binding).await,
        Op::ResetKeyboardBinding {
            default_binding,
            replaced_binding,
        } => ctx.reset_binding(default_binding, replaced_binding).await,
        Op::CreateProject {
            project_id,
            title,
            workspace_root,
            create_folder,
        } => {
            ctx.create_project(project_id, title, workspace_root, create_folder)
                .await
        }
        Op::CreateThread(o) => ctx.create_thread(o).await,
        Op::SendMessage(o) => ctx.send_message(o).await,
        Op::StopThread { thread_id } => ctx.stop_thread(&thread_id).await,
        Op::EmergencyStop { thread_id, run_id } => ctx.emergency_stop(thread_id, run_id).await,
        Op::SetThreadPermissionMode {
            thread_id,
            permission_mode,
        } => ctx.set_permission(thread_id, permission_mode).await,
        Op::VisitThread {
            thread_id,
            visit_time,
        } => ctx.visit_thread(thread_id, visit_time).await,
        Op::MarkThreadUnread { thread_id } => ctx.mark_unread(thread_id).await,
        Op::RenameThread { thread_id, title } => ctx.rename(thread_id, title).await,
        Op::DeleteThread { thread_id } => ctx.delete(thread_id).await,
        Op::RetireThread { thread_id } => ctx.retire(thread_id).await,
        Op::AnswerApprovalRequest {
            thread_id,
            request_id,
            decision,
        } => ctx.answer_approval(thread_id, request_id, decision).await,
        Op::UpdateLocalAgentSettings(s) => ctx.update_local_agent(s).await,
        Op::CheckRequest { provider_id } => ctx.check_request(provider_id).await,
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
    let outcome = match state.check_in_flight.claim(command_id) {
        CheckSlot::Leader { guard, waiter } => {
            spawn_check_request(
                state.clone(),
                commands.clone(),
                command_id.to_string(),
                provider_id,
                guard,
            );
            InFlightCheckRequests::wait(waiter).await
        }
        CheckSlot::Waiter(waiter) => InFlightCheckRequests::wait(waiter).await,
    };
    check_request_outcome_response(state, id, name, command_id, outcome)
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
