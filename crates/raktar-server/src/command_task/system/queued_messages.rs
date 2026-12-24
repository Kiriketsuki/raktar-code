use raktar_core::trim_white_space;
use raktar_wire::{EDIT_QUEUED_MESSAGE, REMOVE_QUEUED_MESSAGE};

use super::super::run_commands::{EditQueuedMessageAction, RunAction, RunCommandRequest};
use super::super::types::{CommandError, RunCommandReply};
use super::CommandHandle;

impl CommandHandle {
    pub async fn edit_queued_message(
        &self,
        command_id: &str,
        thread_id: &str,
        run_id: &str,
        text: &str,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: EDIT_QUEUED_MESSAGE.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::EditQueuedMessage(EditQueuedMessageAction {
                run_id: run_id.to_string(),
                text: text.to_string(),
            }),
        };
        self.submit_run(request).await
    }

    pub async fn remove_queued_message(
        &self,
        command_id: &str,
        thread_id: &str,
        run_id: &str,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: REMOVE_QUEUED_MESSAGE.to_string(),
            thread_id: trim_white_space(thread_id).to_string(),
            action: RunAction::RemoveQueuedMessage {
                run_id: run_id.to_string(),
            },
        };
        self.submit_run(request).await
    }
}
