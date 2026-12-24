use raktar_core::{EmergencyStopOutcome, RunReply};

use super::super::run_commands::{RunAction, RunCommandRequest, encode_emergency_stop_reply};
use super::super::types::{CommandError, RunCommandOutcome, RunCommandReply};
use super::CommandHandle;
use raktar_core::trim_white_space;

const EVENT_EMERGENCY_STOP_REPLY_UPDATE_FAILED: &str = "emergency_stop_reply_update_failed";
const EVENT_EMERGENCY_STOP_REPLY_ENCODE_FAILED: &str = "emergency_stop_reply_encode_failed";

impl CommandHandle {
    pub async fn emergency_stop(
        &self,
        command_id: &str,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<RunCommandReply, CommandError> {
        let thread_id = trim_white_space(thread_id).to_string();
        let request = RunCommandRequest {
            command_id: command_id.to_string(),
            command_name: raktar_wire::EMERGENCY_STOP.to_string(),
            thread_id: thread_id.clone(),
            action: RunAction::EmergencyStop {
                run_id: run_id.map(|id| trim_white_space(id).to_string()),
            },
        };
        let mut reply = self.submit_run(request).await?;
        self.finish_emergency_stop(command_id, &thread_id, &mut reply)
            .await;
        Ok(reply)
    }

    async fn finish_emergency_stop(
        &self,
        command_id: &str,
        thread_id: &str,
        reply: &mut RunCommandReply,
    ) {
        if reply.repeat || !is_accepted_emergency_stop(reply) {
            return;
        }
        let outcome = match self.provider_slot.handle() {
            Some(provider) => provider.emergency_stop_thread(thread_id).await,
            None => EmergencyStopOutcome::Released,
        };
        if let RunCommandOutcome::Accepted {
            reply: RunReply::ThreadEmergencyStopped { outcome: slot },
            ..
        } = &mut reply.outcome
        {
            *slot = outcome;
        }
        self.store_emergency_stop_reply(command_id, outcome).await;
    }

    async fn store_emergency_stop_reply(&self, command_id: &str, outcome: EmergencyStopOutcome) {
        let text = match encode_emergency_stop_reply(outcome) {
            Ok(text) => text,
            Err(error) => {
                log_reply_problem(EVENT_EMERGENCY_STOP_REPLY_ENCODE_FAILED, error.tag());
                return;
            }
        };
        if let Err(error) = self
            .store
            .update_command_reply_text(command_id, &text)
            .await
        {
            log_reply_problem(EVENT_EMERGENCY_STOP_REPLY_UPDATE_FAILED, error.tag());
        }
    }
}

fn is_accepted_emergency_stop(reply: &RunCommandReply) -> bool {
    matches!(
        &reply.outcome,
        RunCommandOutcome::Accepted {
            reply: RunReply::ThreadEmergencyStopped { .. },
            ..
        }
    )
}

fn log_reply_problem(event: &'static str, error_tag: &'static str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = event,
        error_tag = error_tag,
        message = "the emergency stop reply could not be stored"
    );
}
