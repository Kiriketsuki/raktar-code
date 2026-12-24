//! Main window hooks for approval card answers of spec 12.

use gpui::Context;
use raktar_client::{AnswerApprovalRequestReply, ClientError, ConnectionState};

use crate::approval_card::{ApprovalAnswerError, ApprovalAnswerPort, answer_failure};
use crate::approval_decline::DeclineOutcome;
use crate::approval_decline_host::{
    decline_outcome_from_answer_error, decline_outcome_from_client_error,
};
use crate::main_window::MainWindow;

impl MainWindow {
    pub fn set_timeline_answer_port(
        &mut self,
        port: Box<dyn ApprovalAnswerPort>,
        cx: &mut Context<Self>,
    ) {
        self.timeline
            .update(cx, |timeline, _cx| timeline.set_answer_port(port));
    }

    pub fn finish_timeline_answer(
        &mut self,
        command_id: &str,
        result: Result<(), ApprovalAnswerError>,
        cx: &mut Context<Self>,
    ) {
        let decline_outcome = match &result {
            Ok(()) => DeclineOutcome::Accepted,
            Err(error) => decline_outcome_from_answer_error(error.clone()),
        };
        self.timeline.update(cx, |timeline, cx| {
            timeline.answer_finished(command_id, result, cx)
        });
        self.on_decline_answer_finished(command_id, decline_outcome, cx);
    }

    pub(crate) fn apply_approval_answer(
        &mut self,
        command_id: String,
        result: Result<AnswerApprovalRequestReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (card_outcome, decline_outcome) = match result {
            Ok(_) => (Ok(()), DeclineOutcome::Accepted),
            Err(error) => (
                Err(answer_failure(&error)),
                decline_outcome_from_client_error(&error),
            ),
        };
        self.timeline.update(cx, |timeline, cx| {
            timeline.answer_finished(&command_id, card_outcome, cx)
        });
        self.on_decline_answer_finished(&command_id, decline_outcome, cx);
        true
    }

    pub(crate) fn sync_approval_connection(&mut self, cx: &mut Context<Self>) {
        let ready = self.state.connection.state == ConnectionState::Connected;
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_approval_connection_ready(ready, cx)
        });
    }
}
