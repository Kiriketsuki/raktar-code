//! Timeline view state and actions for approval cards of spec 12.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{Context, ScrollHandle};
use raktar_client::ApprovalDecision;

use crate::approval_card::{
    ApprovalAnswerPort, ApprovalAnswers, ApprovalPressOutcome, UnavailableAnswerPort,
};
use crate::client_ids::{new_command_id, random_id_source};
use crate::timeline_model::TimelineModel;
use crate::timeline_view::TimelineView;

type ApprovalScroll = Rc<RefCell<HashMap<String, ScrollHandle>>>;

#[derive(Clone)]
pub(crate) struct ApprovalRenderContext {
    pub answers: ApprovalAnswers,
    pub has_state_operate: bool,
    pub connection_ready: bool,
    pub scroll: ApprovalScroll,
}

pub(crate) struct ApprovalViewState {
    scroll: ApprovalScroll,
    port: Box<dyn ApprovalAnswerPort>,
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
            port: Box::new(UnavailableAnswerPort),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.scroll.borrow_mut().clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: &HashSet<String>) {
        self.scroll.borrow_mut().retain(|id, _| keep.contains(id));
    }

    pub(crate) fn render_context(&self, model: &TimelineModel) -> ApprovalRenderContext {
        ApprovalRenderContext {
            answers: model.approval_answers().clone(),
            has_state_operate: model.has_state_operate(),
            connection_ready: model.connection_ready(),
            scroll: self.scroll.clone(),
        }
    }

    pub(crate) fn set_port(&mut self, port: Box<dyn ApprovalAnswerPort>) {
        self.port = port;
    }

    pub(crate) fn port_mut(&mut self) -> &mut dyn ApprovalAnswerPort {
        &mut *self.port
    }
}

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
        let model = &mut self.model;
        let port = self.approval.port_mut();
        let outcome = model.press_approval(request_id, decision, click_count, &mut make_id, port);
        if !matches!(outcome, ApprovalPressOutcome::Ignored) {
            cx.notify();
        }
    }

    pub fn answer_finished(
        &mut self,
        command_id: &str,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.model.answer_finished(command_id, result) {
            cx.notify();
        }
    }

    pub fn set_approval_connection_ready(&mut self, ready: bool, cx: &mut Context<Self>) {
        self.model.set_connection_ready(ready);
        cx.notify();
    }

    pub fn set_state_operate(&mut self, value: bool, cx: &mut Context<Self>) {
        self.model.set_state_operate(value);
        cx.notify();
    }

    pub fn approval_focus_handle(&self, key: &str) -> Option<gpui::FocusHandle> {
        self.focus.borrow().get(key).cloned()
    }
}
