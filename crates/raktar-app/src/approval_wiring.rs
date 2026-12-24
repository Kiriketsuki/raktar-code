//! Main window hooks for approval card answers of spec 12.

use gpui::Context;

use crate::approval_card::ApprovalAnswerPort;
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
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.timeline.update(cx, |timeline, cx| {
            timeline.answer_finished(command_id, result, cx)
        });
    }

    pub fn set_approval_connection(&mut self, ready: bool, cx: &mut Context<Self>) {
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_approval_connection_ready(ready, cx)
        });
    }
}
