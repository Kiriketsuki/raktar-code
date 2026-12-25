//! Main window wiring for the rejected settings file notice and reset dialog.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{App, Context, Div, Entity, FocusHandle, Stateful, Window, div, px};
use raktar_client::ClientError;

use crate::app_lifecycle::start_server_settings_reset;
use crate::client_ids::{IdError, random_id_source};
use crate::dialog::{Dialog, DialogEvent, DialogView};
use crate::environment_data::EnvironmentViewData;
use crate::main_window::MainWindow;
use crate::notice_view::NoticeActionActivated;
use crate::notices::{Notice, NoticeKind};
use crate::open_parts_state::OpenPartsState;
use crate::settings_reset_model::{
    BindingProblemNoticeModel, ResetDialogContent, ResetDialogState, SettingsProblemBanner,
    SettingsResetAction, SettingsResetEvent, SettingsResetModel, read_settings_file_problem,
};
use crate::settings_reset_texts::{
    KEYBOARD_BINDING_PROBLEM_NOTICE_ID, SETTINGS_REJECTED_NOTICE_ID, SETTINGS_RESET_ACTION_ID,
};

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

/// Test or runtime hook for dispatching `server-settings-reset`.
pub trait SettingsResetCall: Send + Sync + 'static {
    fn start_server_settings_reset(&self, command_id: String);
}

enum DialogOp {
    Open(ResetDialogContent),
    SetBusy(bool),
    Close,
}

type IdSourceFn = Box<dyn FnMut() -> Result<String, IdError>>;

pub struct SettingsResetHost {
    pub(crate) model: SettingsResetModel,
    pub(crate) binding_problem: BindingProblemNoticeModel,
    pub(crate) dialog: Entity<DialogView>,
    pub(crate) reset_call: Option<Arc<dyn SettingsResetCall>>,
    id_source: Option<IdSourceFn>,
    pending_dialog: Vec<DialogOp>,
}

impl SettingsResetHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>, open_parts: Entity<OpenPartsState>) -> Self {
        let dialog = cx.new(|cx| DialogView::new(cx, open_parts));
        Self {
            model: SettingsResetModel::new(),
            binding_problem: BindingProblemNoticeModel::new(),
            dialog,
            reset_call: None,
            id_source: None,
            pending_dialog: Vec::new(),
        }
    }

    pub(crate) fn is_dialog_open(&self, cx: &App) -> bool {
        self.dialog.read(cx).is_open()
    }

    pub(crate) fn dialog_tab_stops(&self, cx: &App) -> (Vec<FocusHandle>, FocusHandle) {
        self.dialog.read_with(cx, |dialog, _| {
            (dialog.tab_stops(), dialog.container_focus().clone())
        })
    }

    pub(crate) fn focus_dialog_fallback(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.is_dialog_open(cx) {
            return false;
        }
        let dialog = self.dialog.clone();
        dialog.update(cx, |dialog, cx| dialog.focus_fallback(window, cx))
    }

    pub(crate) fn with_dialog_layer(
        &mut self,
        root: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<MainWindow>,
    ) -> Stateful<Div> {
        let ops = std::mem::take(&mut self.pending_dialog);
        for op in ops {
            apply_dialog_op(&self.dialog, op, window, cx);
        }
        if !self.dialog.read(cx).is_open() {
            return root;
        }
        root.child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size_full()
                .child(self.dialog.clone()),
        )
    }
}

fn apply_dialog_op(
    dialog: &Entity<DialogView>,
    op: DialogOp,
    window: &mut Window,
    cx: &mut Context<MainWindow>,
) {
    match op {
        DialogOp::Open(content) => {
            let view_model = dialog_from_content(content);
            dialog.update(cx, |view, cx| view.open(view_model, window, cx));
        }
        DialogOp::SetBusy(busy) => {
            dialog.update(cx, |view, cx| view.set_busy(busy, window, cx));
        }
        DialogOp::Close => {
            dialog.update(cx, |view, cx| view.close(window, cx));
        }
    }
}

fn dialog_from_content(content: ResetDialogContent) -> Dialog {
    Dialog::new(content.title, content.text, content.confirm_label)
        .with_busy_label(content.busy_label)
        .with_destructive(true)
        .with_busy(content.busy)
}

pub(crate) fn status_notice(
    id: &'static str,
    kind: NoticeKind,
    text: String,
    reason: Option<String>,
) -> Notice {
    let notice = Notice::timed(id, kind, text);
    match reason {
        Some(reason) => notice.with_reason(reason),
        None => notice,
    }
}

impl MainWindow {
    pub fn set_settings_reset_call(&mut self, call: Arc<dyn SettingsResetCall>) {
        self.settings_reset.reset_call = Some(call);
    }

    pub fn set_settings_reset_id_source(
        &mut self,
        source: impl FnMut() -> Result<String, IdError> + 'static,
    ) {
        self.settings_reset.id_source = Some(Box::new(source));
    }

    pub fn settings_reset_dialog_state(&self) -> ResetDialogState {
        self.settings_reset.model.dialog_state()
    }

    pub fn settings_reset_problem_active(&self) -> bool {
        self.settings_reset.model.problem_active()
    }

    pub fn server_settings(&self) -> Option<&serde_json::Value> {
        self.environment
            .parts()
            .map(|parts| parts.server_settings.as_ref())
    }

    pub(crate) fn settings_reset_banner(&self, connected: bool) -> Option<SettingsProblemBanner> {
        self.settings_reset.model.providers_banner(connected, true)
    }

    pub(crate) fn install_settings_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.settings_reset.dialog.clone();
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _dialog, event: &DialogEvent, window, cx| {
                this.on_settings_reset_dialog_event(event, window, cx);
            },
        );
        self._subscriptions.push(subscription);
    }

    pub(crate) fn sync_settings_reset_environment(&mut self, cx: &mut Context<Self>) {
        let EnvironmentViewData::Live(parts) = &self.environment else {
            return;
        };
        let problem = read_settings_file_problem(&parts.server_settings);
        self.apply_settings_reset_event(SettingsResetEvent::EnvironmentLive { problem }, None, cx);
    }

    pub(crate) fn sync_binding_problem_notice(&mut self, cx: &mut Context<Self>) {
        let EnvironmentViewData::Live(parts) = &self.environment else {
            return;
        };
        let first = parts
            .keyboard_bindings
            .problems
            .first()
            .map(|problem| problem.message.clone());
        let model = std::mem::take(&mut self.settings_reset.binding_problem);
        let (next, notice_text) = model.apply_live_problems(first);
        self.settings_reset.binding_problem = next;
        if let Some(text) = notice_text {
            self.push_notice(
                Notice::timed(
                    KEYBOARD_BINDING_PROBLEM_NOTICE_ID,
                    NoticeKind::Warning,
                    text,
                ),
                cx,
            );
        }
    }

    pub(crate) fn on_settings_reset_notice_dismissed(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == SETTINGS_REJECTED_NOTICE_ID {
            self.apply_settings_reset_event(SettingsResetEvent::NoticeClosed, None, cx);
        }
    }

    pub(crate) fn on_notice_action(
        &mut self,
        event: &NoticeActionActivated,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.notice_id == SETTINGS_REJECTED_NOTICE_ID
            && event.action_id == SETTINGS_RESET_ACTION_ID
        {
            self.request_settings_reset(window, cx);
        }
    }

    pub fn request_settings_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_settings_reset_event(SettingsResetEvent::ResetRequested, Some(window), cx);
    }

    pub fn apply_settings_reset_reply(
        &mut self,
        command_id: String,
        result: Result<(), ClientError>,
        cx: &mut Context<Self>,
    ) {
        self.apply_settings_reset_event(
            SettingsResetEvent::ResetReply { command_id, result },
            None,
            cx,
        );
    }

    fn on_settings_reset_dialog_event(
        &mut self,
        event: &DialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reset_event = match event {
            DialogEvent::Confirmed => SettingsResetEvent::DialogConfirmed,
            DialogEvent::Cancelled => SettingsResetEvent::DialogCancelled,
        };
        self.apply_settings_reset_event(reset_event, Some(window), cx);
    }

    fn apply_settings_reset_event(
        &mut self,
        event: SettingsResetEvent,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let model = std::mem::take(&mut self.settings_reset.model);
        let (next, actions) = if let Some(source) = self.settings_reset.id_source.as_mut() {
            model.apply(event, source.as_mut())
        } else {
            let mut source = random_id_source;
            model.apply(event, &mut source)
        };
        self.settings_reset.model = next;
        for action in actions {
            self.run_settings_reset_action(action, window.as_deref_mut(), cx);
        }
        self.sync_providers_page(cx);
        cx.notify();
    }

    fn run_settings_reset_action(
        &mut self,
        action: SettingsResetAction,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match action {
            SettingsResetAction::ShowProblemNotice {
                id,
                text,
                action_id,
                action_label,
            } => {
                let notice = Notice::until_removed(id, NoticeKind::Warning, text)
                    .with_action(action_id, action_label);
                self.push_notice(notice, cx);
            }
            SettingsResetAction::RemoveProblemNotice { id } => {
                self.remove_notice(id, cx);
            }
            SettingsResetAction::OpenDialog(content) => {
                self.run_dialog_op(DialogOp::Open(content), window, cx);
            }
            SettingsResetAction::SetDialogBusy(busy) => {
                self.run_dialog_op(DialogOp::SetBusy(busy), window, cx);
            }
            SettingsResetAction::CloseDialog => {
                self.run_dialog_op(DialogOp::Close, window, cx);
            }
            SettingsResetAction::SendReset { command_id } => {
                self.dispatch_settings_reset_call(command_id, cx);
            }
            SettingsResetAction::ShowStatusNotice {
                id,
                kind,
                text,
                reason,
            } => {
                self.push_notice(status_notice(id, kind, text, reason), cx);
            }
        }
    }

    fn run_dialog_op(&mut self, op: DialogOp, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(window) = window {
            let pending = std::mem::take(&mut self.settings_reset.pending_dialog);
            for queued in pending {
                apply_dialog_op(&self.settings_reset.dialog, queued, window, cx);
            }
            apply_dialog_op(&self.settings_reset.dialog, op, window, cx);
        } else {
            self.settings_reset.pending_dialog.push(op);
        }
    }

    fn dispatch_settings_reset_call(&mut self, command_id: String, cx: &mut Context<Self>) {
        if let Some(call) = self.settings_reset.reset_call.clone() {
            call.start_server_settings_reset(command_id);
            return;
        }
        if !start_server_settings_reset(cx, command_id.clone()) {
            self.apply_settings_reset_reply(
                command_id,
                Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                cx,
            );
        }
    }
}
