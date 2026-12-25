//! Timeline view state and actions for approval cards of spec 12.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use gpui::{App, Context, Entity, EventEmitter, ScrollHandle};
use raktar_client::ApprovalDecision;

use crate::app_lifecycle::start_approval_answer;
use crate::approval_card::{
    ApprovalAnswerCall, ApprovalAnswerError, ApprovalAnswerPort, ApprovalAnswers,
    ApprovalPressOutcome, LOCAL_SESSION_CAN_OPERATE,
};
use crate::approval_card_view::ApprovalTextCache;
use crate::approval_decline::PendingRequestSnapshot;
use crate::approval_texts::APPROVAL_SHELL_UNAVAILABLE_REASON;
use crate::client_ids::{new_command_id, random_id_source};
use crate::scroll_bar_view::ScrollBarView;
use crate::timeline_model::TimelineModel;
use crate::timeline_view::TimelineView;

type ApprovalScroll = Rc<RefCell<HashMap<String, ItemScrollHandles>>>;

#[derive(Default)]
pub(crate) struct ItemScrollHandles {
    pub detail: ScrollHandle,
    pub reason: Option<ScrollHandle>,
    pub detail_bar: Option<Entity<ScrollBarView>>,
    pub reason_bar: Option<Entity<ScrollBarView>>,
    pub done_bar: Option<Entity<ScrollBarView>>,
}

#[derive(Clone)]
pub(crate) struct ApprovalRenderContext {
    pub answers: ApprovalAnswers,
    pub has_state_operate: bool,
    pub connection_ready: bool,
    pub scroll: ApprovalScroll,
    pub texts: Rc<RefCell<ApprovalTextCache>>,
}

pub(crate) struct ApprovalViewState {
    scroll: ApprovalScroll,
    texts: Rc<RefCell<ApprovalTextCache>>,
    port: Option<Box<dyn ApprovalAnswerPort>>,
}

impl Default for ApprovalViewState {
    fn default() -> Self {
        Self::new()
    }
}

impl ApprovalViewState {
    pub(crate) fn new() -> Self {
        Self {
            scroll: Rc::new(RefCell::new(HashMap::new())),
            texts: Rc::new(RefCell::new(ApprovalTextCache::new())),
            port: None,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.scroll.borrow_mut().clear();
        self.texts.borrow_mut().clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: &HashSet<String>) {
        self.scroll.borrow_mut().retain(|id, _| keep.contains(id));
        self.texts.borrow_mut().retain_ids(keep);
    }

    pub(crate) fn render_context(&self, model: &TimelineModel) -> ApprovalRenderContext {
        ApprovalRenderContext {
            answers: model.approval_answers().clone(),
            has_state_operate: LOCAL_SESSION_CAN_OPERATE,
            connection_ready: model.connection_ready(),
            scroll: self.scroll.clone(),
            texts: self.texts.clone(),
        }
    }

    pub(crate) fn set_port(&mut self, port: Box<dyn ApprovalAnswerPort>) {
        self.port = Some(port);
    }

    #[cfg(test)]
    pub(crate) fn detail_scroll_metrics(&self, item_id: &str) -> (f32, f32) {
        self.scroll
            .borrow()
            .get(item_id)
            .map_or((0.0, 0.0), |handles| {
                (
                    -handles.detail.offset().y.as_f32(),
                    handles.detail.max_offset().y.as_f32(),
                )
            })
    }

    pub(crate) fn port_mut(&mut self) -> Option<&mut dyn ApprovalAnswerPort> {
        self.port
            .as_mut()
            .map(|port| &mut **port as &mut dyn ApprovalAnswerPort)
    }
}

struct ShellAnswerPort<'a> {
    app: &'a App,
}

impl ApprovalAnswerPort for ShellAnswerPort<'_> {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        if start_approval_answer(self.app, call.command_id, call.input) {
            Ok(())
        } else {
            Err(APPROVAL_SHELL_UNAVAILABLE_REASON.to_string())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApprovalAnswerStarted {
    pub thread_id: String,
    pub request_id: String,
}

impl EventEmitter<ApprovalAnswerStarted> for TimelineView {}

impl TimelineView {
    pub fn set_answer_port(&mut self, port: Box<dyn ApprovalAnswerPort>) {
        self.approval.set_port(port);
    }

    pub fn press_approval(
        &mut self,
        request_id: &str,
        decision: ApprovalDecision,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        let mut make_id =
            || new_command_id(random_id_source).map_err(|error| error.message().to_string());
        let outcome = if let Some(port) = self.approval.port_mut() {
            let model = &mut self.model;
            model.press_approval(request_id, decision, click_count, &mut make_id, port)
        } else {
            let app: &App = cx;
            let mut port = ShellAnswerPort { app };
            self.model
                .press_approval(request_id, decision, click_count, &mut make_id, &mut port)
        };
        if matches!(outcome, ApprovalPressOutcome::Started(_))
            && let Some(thread_id) = self.model.thread_id().map(str::to_string)
        {
            cx.emit(ApprovalAnswerStarted {
                thread_id,
                request_id: request_id.to_string(),
            });
        }
        if !matches!(outcome, ApprovalPressOutcome::Ignored) {
            cx.notify();
        }
    }

    pub fn answer_finished(
        &mut self,
        command_id: &str,
        result: Result<(), ApprovalAnswerError>,
        cx: &mut Context<Self>,
    ) {
        if self.model.answer_finished(command_id, result) {
            cx.notify();
        }
    }

    pub fn set_approval_connection_ready(&mut self, ready: bool, cx: &mut Context<Self>) {
        if self.model.set_connection_ready(ready) {
            cx.notify();
        }
    }

    pub fn approval_focus_handle(&self, key: &str) -> Option<gpui::FocusHandle> {
        self.focus.borrow().get(key).cloned()
    }

    pub fn set_held_approvals(&mut self, held: BTreeSet<String>, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        if self.model.set_held_approvals(held) {
            self.sync_rows_full(cx);
            self.ensure_run_status_timer(cx);
            cx.notify();
        }
    }

    pub fn visible_live_approval_count(&self) -> usize {
        self.model.visible_live_approval_count()
    }

    pub fn approval_send_snapshot(&self, held: &BTreeSet<String>) -> Vec<PendingRequestSnapshot> {
        self.model.approval_send_snapshot(held)
    }

    pub fn running_approval_ids(&self, thread_id: &str) -> BTreeSet<String> {
        self.model.running_approval_ids(thread_id)
    }

    pub fn start_decline_answer(
        &mut self,
        command_id: String,
        thread_id: &str,
        request_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let outcome = if let Some(port) = self.approval.port_mut() {
            self.model
                .start_decline_answer(command_id, thread_id, request_id, port)
        } else {
            let app: &App = cx;
            let mut port = ShellAnswerPort { app };
            self.model
                .start_decline_answer(command_id, thread_id, request_id, &mut port)
        };
        cx.notify();
        outcome
    }
}

#[cfg(test)]
#[path = "approval_card_tests.rs"]
mod approval_card_tests;

#[cfg(test)]
#[path = "approval_wheel_tests.rs"]
mod approval_wheel_tests;

#[cfg(test)]
#[path = "approval_reason_tests.rs"]
mod approval_reason_tests;
