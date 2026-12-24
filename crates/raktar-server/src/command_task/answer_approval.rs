//! Answer approval request command on the command handle.

use raktar_messages::ApprovalDecision;

use super::run_commands::{RunAction, RunCommandRequest};
use super::system::CommandHandle;
use super::types::{CommandError, RunCommandReply};

impl CommandHandle {
    pub async fn answer_approval_request(
        &self,
        command_id: &str,
        thread_id: &str,
        request_id: &str,
        decision: ApprovalDecision,
    ) -> Result<RunCommandReply, CommandError> {
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::ANSWER_APPROVAL_REQUEST.to_string(),
            thread_id: raktar_core::trim_white_space(thread_id).to_string(),
            action: RunAction::AnswerApprovalRequest {
                request_id: raktar_core::trim_white_space(request_id).to_string(),
                decision,
            },
        };
        self.submit_run(request).await
    }
}
