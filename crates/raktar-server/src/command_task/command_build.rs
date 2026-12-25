//! Conversion from queued command requests to core commands.

use raktar_core::binding_rules::{BindingRule, ResetBindingRule, SaveBindingRule};
use raktar_core::{
    Command as CoreCommand, CreateThread, DecisionState, DeleteThread, MarkThreadUnread,
    RenameThread, ResetServerSettings, RetireThread, SaveServerSettings, SetThreadPermissionMode,
    VisitThread,
};
use raktar_messages::ActivityItemRecord;
use uuid::Uuid;

use super::super::timestamp::ServerTime;
use super::ENVIRONMENT_STREAM_PREFIX;
use super::types::{CommandPayload, CommandRequest, Rejection};

pub(super) fn build_core_command(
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
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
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
        default_binding: BindingRule,
        replaced_binding: BindingRule,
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
