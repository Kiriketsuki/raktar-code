//! Wiring of the composer chooser, permission mode commands and the agent notice.
//! Spec 10 B6 to B15, B57, B78 to B83, B88, B91 and 04 B125.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Div, Window, div, px};
use raktar_client::{
    CheckRequestInput, CheckRequestReply, ClientError, PermissionMode, SetThreadPermissionModeReply,
};
use serde_json::Value;

use crate::agent_notice::{AgentNoticeKey, AgentNoticeView};
use crate::agent_notice_view::{AgentNoticeActions, render_agent_notice};
use crate::app_lifecycle::{
    has_shell, local_state, request_check, set_drafts, set_last_model_choice,
    start_set_thread_permission_mode, with_drafts,
};
use crate::chooser_model::{
    ChoiceContext, ChooserInput, ChooserViewModel, ComposerTextState, chooser_view_model,
};
use crate::chooser_texts;
use crate::chooser_view::{
    ChooserEvent, ComposerRowTargets, PopupContent, PopupData, render_composer_row,
};
use crate::client_ids::{new_command_id, random_id_source};
use crate::composer_model::{TextCheck, thread_provider};
use crate::composer_row_layout::composer_row_layout;
use crate::local_state::put_draft;
use crate::main_window::MainWindow;
use crate::model_choice::{
    ProviderData, StoredModelChoice, last_choice_for, with_draft_model_choice,
};
use crate::notices::{Notice, NoticeKind};
use crate::permission_mode_view::{
    ModeCommandOutcome, ModePlacement, ModeSendDecision, PermissionModeCommand,
    SetPermissionModeCall, ThreadModeState, failure_notice, thread_record_mode,
    with_draft_permission_mode,
};
use crate::route_view::Route;
use crate::send_machine::SendMachine;
use crate::settings_model::SettingsPageId;
use crate::theme::Theme;
use crate::thread_data::ThreadData;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
const MODE_FAILED_NOTICE_ID: &str = "mode-command-failed";
const AGENT_CHECK_FAILED_NOTICE_ID: &str = "agent-check-failed";
const PROGRESS_NOTE: &str = "The local connection is not ready.";

struct ChooserRouteFacts {
    context: ChoiceContext,
    has_project: bool,
    sending: bool,
    promoting: bool,
    mode_pending: bool,
}

impl MainWindow {
    pub fn set_set_permission_mode_call(&mut self, call: Arc<dyn SetPermissionModeCall>) {
        self.composer.mode_call = Some(call);
    }

    pub(crate) fn install_chooser_events(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        let subscription = cx.subscribe(&popup, |this, _popup, event: &ChooserEvent, cx| {
            this.on_chooser_event(event.clone(), cx);
        });
        self._subscriptions.push(subscription);
    }

    pub(crate) fn on_chooser_event(&mut self, event: ChooserEvent, cx: &mut Context<Self>) {
        self.composer.chooser_route = None;
        match event {
            ChooserEvent::ModelChosen {
                provider_id,
                model_id,
            } => self.choose_draft_model(&provider_id, &model_id, cx),
            ChooserEvent::ModeChosen(mode) => self.choose_mode(mode, cx),
        }
    }

    fn choose_draft_model(&mut self, provider_id: &str, model_id: &str, cx: &mut Context<Self>) {
        let Route::Draft { draft_id } = self.view.route().clone() else {
            return;
        };
        let Some(state) = local_state(cx) else {
            return;
        };
        let Some(draft) = state.drafts.get(&draft_id).cloned() else {
            return;
        };
        let next_draft = with_draft_model_choice(&draft, provider_id, model_id);
        let next = put_draft(state, next_draft);
        set_drafts(cx, next.drafts);
        set_last_model_choice(cx, Some(last_choice_for(provider_id, model_id)));
        cx.notify();
    }

    fn choose_mode(&mut self, mode: PermissionMode, cx: &mut Context<Self>) {
        match self.view.route().clone() {
            Route::Draft { draft_id } => {
                let Some(state) = local_state(cx) else {
                    return;
                };
                let Some(draft) = state.drafts.get(&draft_id).cloned() else {
                    return;
                };
                let next = with_draft_permission_mode(&draft, mode);
                let next = put_draft(state, next);
                set_drafts(cx, next.drafts);
            }
            Route::Thread { thread_id, .. } => {
                self.thread_mode_state_mut(&thread_id).choose_mode(mode);
            }
            Route::Home | Route::Unknown => return,
        }
        cx.notify();
    }

    fn thread_has_data(&self, thread_id: &str) -> bool {
        self.view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(ThreadData::content)
            .and_then(|projection| projection.get("thread"))
            .is_some()
    }

    fn thread_projection_mode(&self, thread_id: &str) -> Option<(PermissionMode, u64)> {
        let projection = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(ThreadData::content)?;
        let thread = projection.get("thread")?;
        let text = thread.get("permission_mode").and_then(Value::as_str);
        let order = projection
            .get("position")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        Some((thread_record_mode(text), order))
    }

    fn thread_mode_state_mut(&mut self, thread_id: &str) -> &mut ThreadModeState {
        let (mode, order) = self
            .thread_projection_mode(thread_id)
            .unwrap_or((PermissionMode::AskFirst, 0));
        self.composer
            .mode_states
            .entry(thread_id.to_string())
            .or_insert_with(|| ThreadModeState::new(thread_id, mode, order))
    }

    pub(crate) fn sync_thread_mode_state(&mut self) {
        let Some(thread_id) = self.current_thread_id() else {
            return;
        };
        let Some(projection) = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(ThreadData::content)
        else {
            return;
        };
        let Some(thread) = projection.get("thread") else {
            return;
        };
        let mode = thread_record_mode(thread.get("permission_mode").and_then(Value::as_str));
        let order = projection
            .get("position")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if let Some(state) = self.composer.mode_states.get_mut(&thread_id) {
            state.apply_thread_mode(mode, order);
        } else {
            self.composer.mode_states.insert(
                thread_id.clone(),
                ThreadModeState::new(thread_id, mode, order),
            );
        }
    }

    fn thread_model_choice(&self, thread_id: &str) -> StoredModelChoice {
        let projection = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(ThreadData::content);
        let thread = projection.and_then(|value| value.get("thread"));
        let provider = thread
            .and_then(|value| value.get("provider"))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
            .or_else(|| thread_provider(self.view.catalog(), thread_id).map(str::to_string));
        let model = thread
            .and_then(|value| value.get("model"))
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string);
        StoredModelChoice {
            provider_id: provider,
            model,
        }
    }

    pub(crate) fn route_model_choice(
        &self,
        route: &Route,
        drafts: &std::collections::BTreeMap<String, crate::local_state::Draft>,
    ) -> Option<StoredModelChoice> {
        match route {
            Route::Thread { thread_id, .. } => Some(self.thread_model_choice(thread_id)),
            Route::Draft { draft_id } => drafts.get(draft_id).map(StoredModelChoice::from_draft),
            Route::Home | Route::Unknown => None,
        }
    }

    fn thread_mode_context(&self, thread_id: &str) -> (String, Option<PermissionMode>, bool) {
        let mode_pending = self
            .composer
            .mode_states
            .get(thread_id)
            .is_some_and(|state| state.in_flight.is_some());
        if !self.thread_has_data(thread_id) {
            return (String::new(), None, mode_pending);
        }
        if let Some(state) = self.composer.mode_states.get(thread_id) {
            return (
                state.confirmed_mode.as_str().to_string(),
                state.pending_mode,
                mode_pending,
            );
        }
        let mode = self
            .thread_projection_mode(thread_id)
            .map(|(mode, _)| mode)
            .unwrap_or(PermissionMode::AskFirst);
        (mode.as_str().to_string(), None, mode_pending)
    }

    fn chooser_route_facts(&self, cx: &App) -> Option<ChooserRouteFacts> {
        match self.view.route() {
            Route::Draft { draft_id } => {
                let draft = with_drafts(cx, |drafts| drafts.get(draft_id).cloned()).flatten()?;
                let has_project = self.view.catalog().project(&draft.project_id).is_some();
                let context = ChoiceContext::Draft {
                    choice: StoredModelChoice::from_draft(&draft),
                    permission_mode: draft.permission_mode.clone(),
                };
                let sending = self.draft_machine_sending(&draft.draft_id);
                Some(ChooserRouteFacts {
                    context,
                    has_project,
                    sending,
                    promoting: draft.is_promoting(),
                    mode_pending: false,
                })
            }
            Route::Thread { thread_id, .. } => {
                let choice = self.thread_model_choice(thread_id);
                let (permission_mode, pending_mode, mode_pending) =
                    self.thread_mode_context(thread_id);
                let context = ChoiceContext::Thread {
                    choice,
                    permission_mode,
                    pending_mode,
                    has_data: self.thread_has_data(thread_id),
                };
                let key = self.current_thread_key();
                let sending = key
                    .and_then(|key| self.composer.machines.get(&key))
                    .is_some_and(SendMachine::is_sending);
                let has_project = self
                    .view
                    .catalog()
                    .thread(thread_id)
                    .is_some_and(|row| self.view.catalog().project(&row.project_id).is_some());
                Some(ChooserRouteFacts {
                    context,
                    has_project,
                    sending,
                    promoting: false,
                    mode_pending,
                })
            }
            Route::Home | Route::Unknown => None,
        }
    }

    pub(crate) fn chooser_view_model(&self, cx: &App) -> Option<ChooserViewModel> {
        let providers = ProviderData::from_environment(&self.environment);
        let text_check = match self.view.route() {
            Route::Thread { .. } => self.composer.text_check,
            Route::Home | Route::Draft { .. } | Route::Unknown => self.drafts.text_check,
        };
        let text = match text_check {
            TextCheck::Empty => ComposerTextState::Blank,
            TextCheck::Ok => ComposerTextState::Ok,
            TextCheck::TooLong { excess } => ComposerTextState::TooLong { excess },
        };
        let connected = self.state.connection.state == raktar_client::ConnectionState::Connected;
        let facts = self.chooser_route_facts(cx)?;
        let input = ChooserInput {
            providers: providers.view(),
            context: facts.context,
            connected,
            can_operate: true,
            check_running: self.composer.notice_check.is_some(),
            text,
            has_project: facts.has_project,
            sending: facts.sending,
            promoting: facts.promoting,
            mode_command_pending: facts.mode_pending,
            notice_state: &self.composer.notice_state,
        };
        Some(chooser_view_model(input))
    }

    pub(crate) fn composer_mode_changing(&self) -> bool {
        self.current_thread_id()
            .and_then(|thread_id| self.composer.mode_states.get(&thread_id))
            .is_some_and(|state| state.in_flight.is_some())
    }

    fn composer_focus_handle(&self, cx: &App) -> Option<gpui::FocusHandle> {
        self.drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.focus_handle(cx)))
    }

    fn chooser_route_key(&self) -> Option<String> {
        match self.view.route() {
            Route::Draft { draft_id } => Some(format!("draft:{draft_id}")),
            Route::Thread { thread_id, .. } => Some(format!("thread:{thread_id}")),
            Route::Home | Route::Unknown => None,
        }
    }

    fn popup_data(view: ChooserViewModel, changing: bool) -> PopupData {
        let mode_label = view
            .mode_label
            .unwrap_or(chooser_texts::PERMISSION_MODE_LABEL)
            .to_string();
        PopupData {
            models: view.model_rows,
            modes: view.mode_rows,
            provider_line: Some(view.provider_line),
            mode_label,
            mode_changing: changing,
            mode_known: view.mode_known,
        }
    }

    pub(crate) fn open_composer_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.chooser_view_model(cx) else {
            return;
        };
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        let Some(focus) = self.composer_focus_handle(cx) else {
            return;
        };
        let changing = self.composer_mode_changing();
        let content = PopupContent {
            data: Self::popup_data(view, changing),
            return_focus: focus,
        };
        popup.update(cx, |popup, cx| popup.open_models(content, window, cx));
        self.composer.chooser_route = self.chooser_route_key();
    }

    pub(crate) fn open_mode_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.chooser_view_model(cx) else {
            return;
        };
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        let Some(focus) = self.composer_focus_handle(cx) else {
            return;
        };
        let changing = self.composer_mode_changing();
        let content = PopupContent {
            data: Self::popup_data(view, changing),
            return_focus: focus,
        };
        popup.update(cx, |popup, cx| popup.open_modes(content, window, cx));
        self.composer.chooser_route = self.chooser_route_key();
    }

    pub(crate) fn sync_chooser_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        if !popup.read_with(cx, |popup, _| popup.is_open()) {
            self.composer.chooser_route = None;
            return;
        }
        let route = self.chooser_route_key();
        if route.is_none() || route != self.composer.chooser_route {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            return;
        }
        let Some(view) = self.chooser_view_model(cx) else {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            return;
        };
        let changing = self.composer_mode_changing();
        let data = Self::popup_data(view, changing);
        popup.update(cx, |popup, cx| popup.refresh(data, cx));
    }

    pub(crate) fn open_provider_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some(SettingsPageId::Providers), window, cx);
    }

    pub(crate) fn composer_control_row(
        &self,
        theme: &Theme,
        view: &ChooserViewModel,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(popup) = self.composer.popup.clone() else {
            return div();
        };
        let layout = composer_row_layout(width, view.mode_placement != ModePlacement::ChooserOnly);
        let changing = self.composer_mode_changing();
        let (stop, stop_click) = self.stop_action(cx);
        let targets = ComposerRowTargets {
            chooser_focus: self.composer.chooser_focus.clone(),
            mode_focus: self.composer.mode_focus.clone(),
            send_focus: self.composer.send_focus.clone(),
            chooser_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.open_composer_chooser(window, cx);
                },
            )),
            mode_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.open_mode_chooser(window, cx);
                },
            )),
            settings_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.open_provider_settings(window, cx);
                },
            )),
            send_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.handle_send_click(window, cx);
                },
            )),
            stop,
            stop_click,
        };
        render_composer_row(theme, view, layout, changing, popup, targets)
    }

    fn stop_action(
        &self,
        cx: &mut Context<Self>,
    ) -> (
        Option<crate::stop_host::StopButtonInput>,
        Option<crate::home_view::ClickAction>,
    ) {
        let stop = self.composer_stop_button();
        let click = stop.as_ref().map(|stop| {
            let run_id = stop.run_id.clone();
            Box::new(cx.listener(
                move |this: &mut MainWindow, event: &ClickEvent, window, cx| {
                    if event.click_count() <= 1 {
                        this.handle_stop_click(run_id.clone(), window, cx);
                    }
                },
            )) as crate::home_view::ClickAction
        });
        (stop, click)
    }

    pub(crate) fn begin_thread_mode_send(
        &mut self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) -> ModeSendDecision {
        if !self.thread_has_data(thread_id) {
            self.composer.awaiting_thread_send = Some(thread_id.to_string());
            return ModeSendDecision::DoNothing;
        }
        self.composer.awaiting_thread_send = None;
        let command_id = match new_command_id(random_id_source) {
            Ok(id) => id,
            Err(error) => {
                self.push_send_id_notice(error.message(), cx);
                return ModeSendDecision::DoNothing;
            }
        };
        self.thread_mode_state_mut(thread_id).begin_send(command_id)
    }

    pub(crate) fn resume_waiting_thread_send(&mut self, cx: &mut Context<Self>) {
        let Some(waiting) = self.composer.awaiting_thread_send.clone() else {
            return;
        };
        if self.current_thread_id().as_deref() != Some(waiting.as_str()) {
            self.composer.awaiting_thread_send = None;
            return;
        }
        if !self.thread_has_data(&waiting) {
            return;
        }
        self.composer.awaiting_thread_send = None;
        self.on_thread_composer_send(cx);
    }

    pub(crate) fn start_mode_command(
        &mut self,
        command: PermissionModeCommand,
        cx: &mut Context<Self>,
    ) {
        let started = if has_shell(cx) {
            start_set_thread_permission_mode(cx, command.command_id.clone(), command.input.clone())
        } else if let Some(call) = self.composer.mode_call.clone() {
            call.start_set_permission_mode(command.command_id.clone(), command.input.clone());
            true
        } else {
            false
        };
        if !started {
            let error = ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE);
            self.apply_mode_command_result(command.command_id, Err(error), cx);
        }
    }

    fn mode_command_thread(&self, command_id: &str) -> Option<String> {
        self.composer
            .mode_states
            .iter()
            .find(|(_, state)| {
                state
                    .in_flight
                    .as_ref()
                    .is_some_and(|command| command.command_id == command_id)
            })
            .map(|(thread_id, _)| thread_id.clone())
    }

    pub(crate) fn apply_mode_command_result(
        &mut self,
        command_id: String,
        result: Result<SetThreadPermissionModeReply, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let Some(thread_id) = self.mode_command_thread(&command_id) else {
            return;
        };
        let current = self.current_thread_id();
        let Some(state) = self.composer.mode_states.get_mut(&thread_id) else {
            return;
        };
        let outcome = finish_mode_command(state, &command_id, result, current.as_deref());
        self.dispatch_mode_outcome(outcome, cx);
        self.sync_chooser_popup(cx);
        cx.notify();
    }

    fn dispatch_mode_outcome(&mut self, outcome: ModeCommandOutcome, cx: &mut Context<Self>) {
        match outcome {
            ModeCommandOutcome::SendMessage => self.on_thread_composer_send(cx),
            ModeCommandOutcome::StartModeCommand(command) => self.start_mode_command(command, cx),
            ModeCommandOutcome::Failed { reason } => self.push_mode_failure(&reason, cx),
            ModeCommandOutcome::DroppedWrongThread => {
                self.push_mode_failure(chooser_texts::MODE_OTHER_THREAD_REASON, cx);
            }
            ModeCommandOutcome::Ignored => {}
        }
    }

    fn push_mode_failure(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.push_notice(
            Notice::timed(
                MODE_FAILED_NOTICE_ID,
                NoticeKind::Error,
                failure_notice(reason),
            ),
            cx,
        );
    }

    pub(crate) fn fail_mode_commands_on_connection_loss(&mut self, cx: &mut Context<Self>) {
        if self.state.connection.state == raktar_client::ConnectionState::Connected {
            return;
        }
        let command_ids: Vec<String> = self
            .composer
            .mode_states
            .values()
            .filter_map(|state| {
                state
                    .in_flight
                    .as_ref()
                    .map(|command| command.command_id.clone())
            })
            .collect();
        for command_id in command_ids {
            let Some(thread_id) = self.mode_command_thread(&command_id) else {
                continue;
            };
            let Some(state) = self.composer.mode_states.get_mut(&thread_id) else {
                continue;
            };
            let outcome = state.on_command_lost(&command_id, PROGRESS_NOTE.to_string());
            if matches!(outcome, ModeCommandOutcome::Failed { .. }) {
                self.push_mode_failure(PROGRESS_NOTE, cx);
            }
        }
        self.sync_chooser_popup(cx);
    }

    pub(crate) fn agent_notice_view(&self, cx: &App) -> Option<AgentNoticeView> {
        self.chooser_view_model(cx)?.agent_notice
    }

    pub(crate) fn agent_notice_layer(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let view = self.agent_notice_view(cx)?;
        let provider_id = view.key.provider_id.clone();
        let key = view.key.clone();
        let actions = AgentNoticeActions {
            check_click: Box::new(cx.listener(
                move |this: &mut MainWindow, _: &ClickEvent, _window, cx| {
                    this.check_agent_notice(provider_id.clone(), cx);
                },
            )),
            settings_click: Box::new(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.open_provider_settings(window, cx);
                },
            )),
            close_click: Box::new(cx.listener(
                move |this: &mut MainWindow, _: &ClickEvent, _window, cx| {
                    this.dismiss_agent_notice(key.clone(), cx);
                },
            )),
            check_focus: &self.composer.notice_check_focus,
            settings_focus: &self.composer.notice_settings_focus,
            close_focus: &self.composer.notice_close_focus,
        };
        let notice = render_agent_notice(theme, &view, actions);
        Some(
            div()
                .absolute()
                .top(px(crate::theme::TOP_BAR_HEIGHT))
                .left(px(0.0))
                .right(px(0.0))
                .child(notice),
        )
    }

    fn check_agent_notice(&mut self, provider_id: String, cx: &mut Context<Self>) {
        if self.composer.notice_check.is_some() {
            return;
        }
        let command_id = match new_command_id(random_id_source) {
            Ok(id) => id,
            Err(error) => {
                self.push_notice(
                    Notice::timed(
                        AGENT_CHECK_FAILED_NOTICE_ID,
                        NoticeKind::Error,
                        format!("The agent check failed: {}", error.message()),
                    ),
                    cx,
                );
                return;
            }
        };
        self.composer.notice_check = Some(command_id.clone());
        let input = CheckRequestInput {
            provider_id: Some(provider_id),
        };
        if !request_check(cx, command_id.clone(), input) {
            self.composer.notice_check = None;
            let error = ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE);
            self.push_notice(
                Notice::timed(
                    AGENT_CHECK_FAILED_NOTICE_ID,
                    NoticeKind::Error,
                    format!("The agent check failed: {}", error.message()),
                ),
                cx,
            );
        }
        cx.notify();
    }

    fn dismiss_agent_notice(&mut self, key: AgentNoticeKey, cx: &mut Context<Self>) {
        self.composer.notice_state.dismiss(key);
        cx.notify();
    }

    pub(crate) fn observe_notice_check_result(
        &mut self,
        command_id: &str,
        result: &Result<CheckRequestReply, ClientError>,
        cx: &mut Context<Self>,
    ) {
        if self.composer.notice_check.as_deref() != Some(command_id) {
            return;
        }
        self.composer.notice_check = None;
        if let Err(error) = result {
            self.push_notice(
                Notice::timed(
                    AGENT_CHECK_FAILED_NOTICE_ID,
                    NoticeKind::Error,
                    format!("The agent check failed: {}", error.message()),
                ),
                cx,
            );
        }
        cx.notify();
    }
}

fn finish_mode_command(
    state: &mut ThreadModeState,
    command_id: &str,
    result: Result<SetThreadPermissionModeReply, ClientError>,
    current_thread_id: Option<&str>,
) -> ModeCommandOutcome {
    if let Err(error) = &result
        && error.refusal().is_none()
    {
        return state.on_command_lost(command_id, error.message().to_string());
    }
    let next_id = match new_command_id(random_id_source) {
        Ok(id) => id,
        Err(error) => {
            return state.on_command_finished(
                command_id,
                Err(error.message().to_string()),
                current_thread_id,
                0,
                String::new(),
            );
        }
    };
    match result {
        Ok(reply) => {
            let order = u64::try_from(reply.cursor).unwrap_or(0);
            state.on_command_finished(command_id, Ok(()), current_thread_id, order, next_id)
        }
        Err(error) => state.on_command_finished(
            command_id,
            Err(error.message().to_string()),
            current_thread_id,
            0,
            next_id,
        ),
    }
}
