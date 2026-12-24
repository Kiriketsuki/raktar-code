//! Main window hooks for approval card answers of spec 12.

use gpui::Context;
use raktar_client::{AnswerApprovalRequestReply, ClientError, ConnectionState};

use crate::approval_card::{ApprovalAnswerError, ApprovalAnswerPort, answer_failure};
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
        self.timeline.update(cx, |timeline, cx| {
            timeline.answer_finished(command_id, result, cx)
        });
    }

    pub(crate) fn apply_approval_answer(
        &mut self,
        command_id: String,
        result: Result<AnswerApprovalRequestReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let outcome = match result {
            Ok(_) => Ok(()),
            Err(error) => Err(answer_failure(&error)),
        };
        self.finish_timeline_answer(&command_id, outcome, cx);
        true
    }

    pub(crate) fn sync_approval_connection(&mut self, cx: &mut Context<Self>) {
        let ready = self.state.connection.state == ConnectionState::Connected;
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_approval_connection_ready(ready, cx)
        });
    }
}
