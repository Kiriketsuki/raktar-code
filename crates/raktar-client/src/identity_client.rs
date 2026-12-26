//! Identity-bound handle that checks the target server identity before each send.

use std::sync::Arc;

use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CHECK_REQUEST, CREATE_THREAD, DELETE_THREAD, EDIT_QUEUED_MESSAGE,
    EMERGENCY_STOP, HistoryPageReply, LOCAL_AGENT_SETTINGS_UPDATE, MARK_THREAD_UNREAD,
    PROJECT_CREATE, REMOVE_QUEUED_MESSAGE, RENAME_THREAD, SEND_MESSAGE, SERVER_SETTINGS_RESET,
    SET_THREAD_PERMISSION_MODE, STOP_THREAD, VISIT_THREAD,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;
use crate::file_content::FileContentResult;
use crate::file_diff::FileDiffResult;
use crate::queued_messages::{
    BAD_EDIT_REPLY, BAD_REMOVE_REPLY, EditQueuedMessageInput, EditQueuedMessageReply,
    RemoveQueuedMessageInput, RemoveQueuedMessageReply, edit_queued_message_payload,
    remove_queued_message_payload,
};
use crate::settings::{BAD_RESET_REPLY, ServerSettingsResetReply};
use crate::thread_actions::{
    BAD_DELETE_REPLY, BAD_RENAME_REPLY, DeleteThreadInput, DeleteThreadReply, RenameThreadInput,
    RenameThreadReply, delete_thread_payload, rename_thread_payload,
};
use crate::typed_commands::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, BAD_ANSWER_REPLY, BAD_CHECK_REPLY,
    BAD_EMERGENCY_STOP_REPLY, BAD_MARK_UNREAD_REPLY, BAD_PERMISSION_MODE_REPLY, BAD_PROJECT_REPLY,
    BAD_SEND_REPLY, BAD_SETTINGS_REPLY, BAD_STOP_REPLY, BAD_THREAD_REPLY, BAD_VISIT_REPLY,
    CheckRequestInput, CheckRequestReply, CreateProjectInput, CreateProjectReply,
    CreateThreadInput, CreateThreadReply, EmergencyStopInput, EmergencyStopReply,
    LocalAgentSettingsReply, LocalAgentSettingsUpdate, MarkThreadUnreadInput,
    MarkThreadUnreadReply, SendMessageInput, SendMessageReply, SetThreadPermissionModeInput,
    SetThreadPermissionModeReply, StopThreadInput, StopThreadReply, VisitThreadInput,
    VisitThreadReply, answer_approval_request_payload, check_request_payload,
    create_thread_payload, emergency_stop_payload, local_agent_settings_payload,
    mark_thread_unread_payload, project_create_payload, send_message_payload,
    set_thread_permission_mode_payload, stop_thread_payload, visit_thread_payload,
};

/// Client handle bound to the environment identity shown when a call started.
#[derive(Clone)]
pub struct IdentityClient {
    client: Arc<ConnectionClient>,
    expected_identity: String,
}

macro_rules! cmd_methods {
    ($(($name:ident, $cmd:expr, $input:ty, $reply:ty, $payload:path, $bad:expr)),* $(,)?) => {
        $(
            pub async fn $name(&self, id: &str, input: $input) -> Result<$reply, ClientError> {
                self.send(id, $cmd, $payload(&input), $bad).await
            }
        )*
    };
}

impl IdentityClient {
    pub(crate) fn new(client: Arc<ConnectionClient>, expected_identity: String) -> Self {
        Self {
            client,
            expected_identity,
        }
    }

    fn expected(&self) -> Option<String> {
        Some(self.expected_identity.clone())
    }

    /// Run one command after verifying the server identity matches.
    pub async fn command(
        &self,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        self.client
            .command_with_identity(self.expected(), command_id, name, payload)
            .await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        command_id: &str,
        name: &str,
        payload: Value,
        bad_reply: &'static str,
    ) -> Result<T, ClientError> {
        let reply = self.command(command_id, name, payload).await?;
        serde_json::from_value(reply).map_err(|_| ClientError::protocol(bad_reply))
    }

    cmd_methods! {
        (create_project, PROJECT_CREATE, CreateProjectInput, CreateProjectReply, project_create_payload, BAD_PROJECT_REPLY),
        (create_thread, CREATE_THREAD, CreateThreadInput, CreateThreadReply, create_thread_payload, BAD_THREAD_REPLY),
        (send_message, SEND_MESSAGE, SendMessageInput, SendMessageReply, send_message_payload, BAD_SEND_REPLY),
        (stop_thread, STOP_THREAD, StopThreadInput, StopThreadReply, stop_thread_payload, BAD_STOP_REPLY),
        (emergency_stop, EMERGENCY_STOP, EmergencyStopInput, EmergencyStopReply, emergency_stop_payload, BAD_EMERGENCY_STOP_REPLY),
        (set_thread_permission_mode, SET_THREAD_PERMISSION_MODE, SetThreadPermissionModeInput, SetThreadPermissionModeReply, set_thread_permission_mode_payload, BAD_PERMISSION_MODE_REPLY),
        (visit_thread, VISIT_THREAD, VisitThreadInput, VisitThreadReply, visit_thread_payload, BAD_VISIT_REPLY),
        (mark_thread_unread, MARK_THREAD_UNREAD, MarkThreadUnreadInput, MarkThreadUnreadReply, mark_thread_unread_payload, BAD_MARK_UNREAD_REPLY),
        (answer_approval_request, ANSWER_APPROVAL_REQUEST, AnswerApprovalRequestInput, AnswerApprovalRequestReply, answer_approval_request_payload, BAD_ANSWER_REPLY),
        (update_local_agent_settings, LOCAL_AGENT_SETTINGS_UPDATE, LocalAgentSettingsUpdate, LocalAgentSettingsReply, local_agent_settings_payload, BAD_SETTINGS_REPLY),
        (check_request, CHECK_REQUEST, CheckRequestInput, CheckRequestReply, check_request_payload, BAD_CHECK_REPLY),
        (rename_thread, RENAME_THREAD, RenameThreadInput, RenameThreadReply, rename_thread_payload, BAD_RENAME_REPLY),
        (delete_thread, DELETE_THREAD, DeleteThreadInput, DeleteThreadReply, delete_thread_payload, BAD_DELETE_REPLY),
        (edit_queued_message, EDIT_QUEUED_MESSAGE, EditQueuedMessageInput, EditQueuedMessageReply, edit_queued_message_payload, BAD_EDIT_REPLY),
        (remove_queued_message, REMOVE_QUEUED_MESSAGE, RemoveQueuedMessageInput, RemoveQueuedMessageReply, remove_queued_message_payload, BAD_REMOVE_REPLY),
    }

    pub async fn reset_server_settings(
        &self,
        id: &str,
    ) -> Result<ServerSettingsResetReply, ClientError> {
        self.send(
            id,
            SERVER_SETTINGS_RESET,
            Value::Object(Map::new()),
            BAD_RESET_REPLY,
        )
        .await
    }

    pub async fn read_file_content(
        &self,
        folder: &str,
        file_path: &str,
    ) -> Result<FileContentResult, ClientError> {
        self.client
            .read_file_content_with_identity(self.expected(), folder, file_path)
            .await
    }

    pub async fn read_file_diff(
        &self,
        folder: &str,
        file_path: &str,
        previous_path: Option<&str>,
        ignore_white_space: bool,
    ) -> Result<FileDiffResult, ClientError> {
        self.client
            .read_file_diff_with_identity(
                self.expected(),
                folder,
                file_path,
                previous_path,
                ignore_white_space,
            )
            .await
    }

    pub async fn read_history_page(
        &self,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPageReply, ClientError> {
        self.client
            .read_history_page_with_identity(self.expected(), thread_id, cursor)
            .await
    }
}
