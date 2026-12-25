//! Main window hooks for older thread history paging of spec 11 B30 to B35 and E12 to E14.

use gpui::{App, Context};

use crate::main_window::MainWindow;
use crate::shell_runner::HistoryPageResult;
use crate::timeline_history::{
    HistoryLoadPort, HistoryPageOutcome, HistoryPhase, history_failure_reason,
};

impl MainWindow {
    pub fn timeline_history_phase(&self, cx: &App) -> HistoryPhase {
        self.timeline.read(cx).history_phase().clone()
    }

    pub fn timeline_is_going_to_start(&self, cx: &App) -> bool {
        self.timeline.read(cx).is_going_to_start()
    }

    pub fn set_timeline_history_port(
        &mut self,
        port: Box<dyn HistoryLoadPort>,
        cx: &mut Context<Self>,
    ) {
        self.timeline
            .update(cx, |timeline, _cx| timeline.set_history_port(port));
    }

    pub fn press_timeline_load_older_history(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.press_load_older_history(cx));
    }

    pub fn finish_timeline_history_load(
        &mut self,
        request_id: u64,
        thread_id: &str,
        request_token: &str,
        result: Result<HistoryPageOutcome, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.timeline.update(cx, |timeline, cx| {
            timeline.finish_history_load(request_id, thread_id, request_token, result, cx)
        })
    }

    pub(crate) fn apply_history_page_result(
        &mut self,
        environment_id: Option<String>,
        request_id: u64,
        thread_id: String,
        token: String,
        result: HistoryPageResult,
        cx: &mut Context<Self>,
    ) -> bool {
        if !crate::thread_data::thread_data_fits_identity(
            self.state.connection.identity.as_deref(),
            environment_id.as_deref(),
        ) {
            return false;
        }
        let outcome = match result.0 {
            Ok(reply) => Ok(HistoryPageOutcome {
                items: reply.items,
                next_cursor: reply.next_cursor,
                has_older_items: reply.has_older_items,
            }),
            Err(error) => Err(history_failure_reason(&error)),
        };
        self.timeline.update(cx, |timeline, cx| {
            timeline.finish_history_load(request_id, &thread_id, &token, outcome, cx)
        })
    }
}
