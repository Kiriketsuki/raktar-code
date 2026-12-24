//! GPUI wiring for the shared composer, focus rules and saved text recovery.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, FocusHandle, Role, Stateful, WeakEntity, Window,
    div, px, rgb,
};
use raktar_client::{CreateThreadInput, SendMessageInput};

use crate::app_lifecycle::{
    local_state, saved_text_recovery_needed, saved_unsent_text, set_drafts, set_thread_text,
    set_thread_texts,
};
use crate::composer_model::{
    ActivationFocus, FocusPlace, KeyModifiers, RecoveryFactsKey, ScrollAction, SendBlocker,
    TextCheck, UnfocusedDecision, activation_focus_target, live_data_facts, recovery_facts_key,
    send_blocker_from_check, text_check, thread_provider, thread_text_key, unfocused_key_decision,
};
use crate::composer_texts;
use crate::composer_view::ComposerView;
use crate::local_state::{LocalState, ThreadTextKey, set_draft_text as set_draft_text_in_state};
use crate::main_window::MainWindow;
use crate::model_choice::{ProviderData, provider_available};
use crate::notice_view::StandingNoticeView;
use crate::notices::{Notice, NoticeKind};
use crate::promoting_draft_recovery::{
    PromotingAnswer, PromotingRecovery, PromotingRecoveryAction,
};
use crate::route_view::Route;
use crate::saved_text::{SavedTextEffect, resolve_saved_text_on_start};
use crate::send_machine::{NoticeCause, SendMachine, SendOutcome};
use crate::shortcuts::Platform;
use crate::stop_host::StopButtonInput;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};
use crate::timeline_layout::column_layout;
use crate::timeline_rows::EarlyMessage;

const RECOVERED_COPY_PREFIX: &str = "recover-copy-";

struct LookupRestore {
    draft_id: String,
    typed: String,
    original: String,
    notice_id: String,
}

fn read_lookup_restores(
    state: &LocalState,
    environment_id: &str,
    thread_id: &str,
    actions: &[PromotingRecoveryAction],
    cx: &gpui::App,
) -> Vec<LookupRestore> {
    let key = ThreadTextKey::new(environment_id.to_string(), thread_id.to_string());
    actions
        .iter()
        .filter_map(|action| match action {
            PromotingRecoveryAction::Restore { draft_id } => {
                state.drafts.get(draft_id).map(|draft| LookupRestore {
                    draft_id: draft_id.clone(),
                    typed: saved_unsent_text(cx, &key).unwrap_or_default(),
                    original: draft.text.clone(),
                    notice_id: draft
                        .first_message_id
                        .clone()
                        .unwrap_or_else(|| draft_id.clone()),
                })
            }
            _ => None,
        })
        .collect()
}

pub trait SendMessageCall: Send + Sync + 'static {
    fn start_send_message(&self, command_id: String, input: SendMessageInput);
}

pub trait CreateThreadCall: Send + Sync + 'static {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput);
}

pub struct ComposerHost {
    pub(crate) machines: BTreeMap<ThreadTextKey, SendMachine>,
    pub(crate) pending_saves: BTreeMap<String, ThreadTextKey>,
    pub(crate) send_call: Option<Arc<dyn SendMessageCall>>,
    pub(crate) create_call: Option<Arc<dyn CreateThreadCall>>,
    pub(crate) early: BTreeMap<ThreadTextKey, EarlyMessage>,
    pub(crate) accepted_early: BTreeSet<ThreadTextKey>,
    pub(crate) promoting_recovery: PromotingRecovery,
    pub(crate) bound_thread: Option<ThreadTextKey>,
    pub(crate) preserve_thread_bind: Option<ThreadTextKey>,
    pub(crate) reset_pending: bool,
    pub(crate) focus_pending: bool,
    pub(crate) notice_copies: BTreeMap<String, (ThreadTextKey, String)>,
    pub(crate) deferred: Vec<(ThreadTextKey, String, SendOutcome)>,
    pub(crate) recovery_facts: Option<RecoveryFactsKey>,
    pub(crate) text_check: TextCheck,
    pub send_focus: FocusHandle,
    pub area_width: f32,
}

impl ComposerHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            machines: BTreeMap::new(),
            pending_saves: BTreeMap::new(),
            send_call: None,
            create_call: None,
            early: BTreeMap::new(),
            accepted_early: BTreeSet::new(),
            promoting_recovery: PromotingRecovery::new(),
            bound_thread: None,
            preserve_thread_bind: None,
            reset_pending: false,
            focus_pending: false,
            notice_copies: BTreeMap::new(),
            deferred: Vec::new(),
            recovery_facts: None,
            text_check: TextCheck::Empty,
            send_focus: cx.focus_handle().tab_stop(true),
            area_width: 0.0,
        }
    }
}

pub struct ThreadComposerInput {
    pub composer: Entity<ComposerView>,
    pub composer_width: f32,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub limit_notice: Option<String>,
    pub banner: Option<Entity<StandingNoticeView>>,
    pub stop_button: Option<StopButtonInput>,
    pub send_focus: FocusHandle,
    pub on_area_width: WeakEntity<MainWindow>,
}

impl MainWindow {
    pub(crate) fn route_has_composer(&self) -> bool {
        matches!(
            self.view.route(),
            Route::Draft { .. } | Route::Thread { .. }
        )
    }

    pub fn replace_composer_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(composer) = self.drafts.composer.clone() {
            composer.update(cx, |composer, cx| composer.set_text(text, cx));
        }
        self.composer.text_check = text_check(text);
        if let Some(key) = self.current_thread_key() {
            set_thread_text(cx, &key, text.to_string());
        } else if self.view.route().draft_id().is_some() {
            self.drafts.text_check = self.composer.text_check;
        }
    }

    pub(crate) fn on_thread_text_changed(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        self.composer.text_check = text_check(&text);
        set_thread_text(cx, &key, text);
    }

    pub(crate) fn on_composer_scroll(&mut self, action: ScrollAction, cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| {
            timeline.apply_composer_scroll(action, cx)
        });
    }

    pub(crate) fn sync_thread_composer(&mut self, cx: &mut Context<Self>) {
        let previous = self.composer.bound_thread.clone();
        let preserve = self.composer.preserve_thread_bind.take();
        let Some(key) = self.current_thread_key() else {
            if let Some(old) = previous {
                self.drop_accepted_early(&old);
            }
            self.composer.bound_thread = None;
            self.composer.reset_pending = false;
            self.composer.focus_pending = false;
            self.composer.text_check = TextCheck::Empty;
            return;
        };
        if self.composer.bound_thread.as_ref() == Some(&key) {
            return;
        }
        if previous.is_none() && preserve.as_ref() == Some(&key) {
            self.composer.bound_thread = Some(key.clone());
            self.composer.reset_pending = false;
            self.composer.focus_pending = false;
            let text = saved_unsent_text(cx, &key).unwrap_or_default();
            self.composer.text_check = text_check(&text);
            self.sync_early_row_for_thread(&key, cx);
            return;
        }
        if let Some(old) = previous {
            self.drop_accepted_early(&old);
        }
        self.composer.bound_thread = Some(key.clone());
        self.composer.reset_pending = true;
        self.composer.focus_pending = true;
        let text = saved_unsent_text(cx, &key).unwrap_or_default();
        self.composer.text_check = text_check(&text);
        if let Some(composer) = self.drafts.composer.clone() {
            composer.update(cx, |composer, cx| composer.set_text(&text, cx));
        }
        self.sync_early_row_for_thread(&key, cx);
    }

    fn drop_accepted_early(&mut self, key: &ThreadTextKey) {
        if self.composer.accepted_early.remove(key) {
            self.composer.early.remove(key);
        }
    }

    fn sync_early_row_for_thread(&self, key: &ThreadTextKey, cx: &mut Context<Self>) {
        let early = self.composer.early.get(key).cloned();
        let timeline = self.timeline.clone();
        timeline.update(cx, |timeline, cx| timeline.set_early(early, cx));
    }

    pub(crate) fn apply_thread_composer_requests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.composer.reset_pending && !self.composer.focus_pending {
            return;
        }
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        if self.composer.reset_pending {
            window.notify_text_input_changed(&handle);
            window.notify_text_selection_changed(&handle);
            self.composer.reset_pending = false;
        }
        if self.composer.focus_pending
            && self.open_parts.read(cx).is_empty()
            && matches!(self.view.route(), Route::Thread { .. })
        {
            window.focus(&handle, cx);
            self.composer.focus_pending = false;
        }
    }

    pub(crate) fn on_window_activation_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.view.route(),
            Route::Draft { .. } | Route::Thread { .. }
        ) {
            return;
        }
        let open_parts = self.open_parts.read(cx).len();
        let has_selection = self
            .timeline
            .read_with(cx, |timeline, cx| timeline.has_text_selection(cx));
        let focus = if has_selection {
            ActivationFocus::TimelineSelection
        } else {
            self.activation_focus_place(window, cx)
        };
        if !activation_focus_target(true, focus, open_parts) {
            return;
        }
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        if !handle.is_focused(window) {
            window.focus(&handle, cx);
            cx.notify();
        }
    }

    fn activation_focus_place(&self, window: &Window, cx: &Context<Self>) -> ActivationFocus {
        let Some(composer) = self.drafts.composer.clone() else {
            return ActivationFocus::Free;
        };
        let composer_handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        match window.focused(cx) {
            None => ActivationFocus::Free,
            Some(handle) if handle == composer_handle => ActivationFocus::Composer,
            Some(handle) if handle == self.root_focus => ActivationFocus::Free,
            Some(handle) if self.is_sidebar_row_focus_from_key(&handle) => {
                ActivationFocus::SidebarRowFromKey
            }
            Some(_) => ActivationFocus::Control,
        }
    }

    pub(crate) fn handle_unfocused_composer_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            self.view.route(),
            Route::Draft { .. } | Route::Thread { .. }
        ) {
            return false;
        }
        let Some(composer) = self.drafts.composer.clone() else {
            return false;
        };
        let composer_handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
        let focus = match window.focused(cx) {
            None => FocusPlace::Free,
            Some(handle) if handle == composer_handle => FocusPlace::Composer,
            Some(handle) if handle == self.root_focus => FocusPlace::Free,
            Some(_) => FocusPlace::Control,
        };
        let modifiers = composer_modifiers(event.keystroke.modifiers);
        let key = event.keystroke.key.as_str();
        let has_char = event.keystroke.key_char.is_some();
        let open_parts = self.open_parts.read(cx).len();
        if unfocused_key_decision(
            key,
            modifiers,
            has_char,
            Platform::current(),
            focus,
            open_parts,
        ) != UnfocusedDecision::Paste
        {
            return false;
        }
        self.paste_into_composer(window, cx);
        true
    }

    fn paste_into_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.drafts.composer.clone() else {
            return;
        };
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            composer.update(cx, |composer, cx| composer.append_text(&text, window, cx));
        } else {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn apply_saved_text_recovery(&mut self, cx: &mut Context<Self>) {
        if !saved_text_recovery_needed(cx) {
            return;
        }
        let Some(environment_id) = self.state.connection.identity.clone() else {
            return;
        };
        self.recover_promoting_drafts(&environment_id, cx);
        let key = recovery_facts_key(&environment_id, self.view.catalog(), self.view.thread());
        if self.composer.recovery_facts.as_ref() == Some(&key) {
            return;
        }
        self.composer.recovery_facts = Some(key);
        let facts = live_data_facts(&environment_id, self.view.catalog(), self.view.thread());
        let Some(state) = local_state(cx) else {
            return;
        };
        let mut copy_state = state.clone();
        copy_state.drafts.retain(|_, draft| !draft.is_promoting());
        let (next, effects) = resolve_saved_text_on_start(copy_state, &facts);
        if next.thread_texts != state.thread_texts {
            set_thread_texts(cx, next.thread_texts.clone());
        }
        for effect in effects {
            self.apply_saved_text_effect(effect, cx);
        }
    }

    fn recover_promoting_drafts(&mut self, environment_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(state) = local_state(cx) else {
            return false;
        };
        let is_live = self.view.catalog().phase == raktar_client::CatalogPhase::Live;
        let actions =
            self.composer
                .promoting_recovery
                .on_live_data(&state, environment_id, is_live);
        if actions.is_empty() {
            return false;
        }
        for action in actions {
            if let crate::promoting_draft_recovery::PromotingRecoveryAction::RequestThread {
                thread_id,
                ..
            } = action
            {
                let first_message_id = state
                    .drafts
                    .values()
                    .find(|draft| {
                        draft.promotion_target.as_ref().is_some_and(|target| {
                            target.thread_id == thread_id && !draft.promotion_started_this_run
                        })
                    })
                    .and_then(|draft| draft.first_message_id.clone());
                let started = crate::app_lifecycle::start_thread_lookup(
                    cx,
                    thread_id.clone(),
                    first_message_id,
                );
                if !started {
                    self.composer.promoting_recovery.on_thread_answer(
                        &state,
                        environment_id,
                        &thread_id,
                        PromotingAnswer::NoAnswerYet,
                    );
                }
            }
        }
        true
    }

    pub(crate) fn apply_thread_lookup(
        &mut self,
        thread_id: &str,
        answer: PromotingAnswer,
        cx: &mut Context<Self>,
    ) {
        let Some(environment_id) = self.state.connection.identity.clone() else {
            return;
        };
        let Some(state) = local_state(cx) else {
            return;
        };
        let actions = self.composer.promoting_recovery.on_thread_answer(
            &state,
            &environment_id,
            thread_id,
            answer,
        );
        if actions.is_empty() {
            return;
        }
        let restored = read_lookup_restores(&state, &environment_id, thread_id, &actions, cx);
        self.apply_lookup_restores(state, &environment_id, thread_id, &actions, restored, cx);
    }

    fn apply_lookup_restores(
        &mut self,
        state: LocalState,
        environment_id: &str,
        thread_id: &str,
        actions: &[PromotingRecoveryAction],
        restored: Vec<LookupRestore>,
        cx: &mut Context<Self>,
    ) {
        let mut next = state;
        for action in actions {
            next = crate::promoting_draft_recovery::apply_promoting_action(next, action);
        }
        for restore in restored {
            let key = ThreadTextKey::new(environment_id.to_string(), thread_id.to_string());
            let typed_empty = restore.typed.is_empty();
            let final_text = if typed_empty {
                restore.original.clone()
            } else {
                next = set_draft_text_in_state(next, &restore.draft_id, restore.typed.clone());
                set_thread_text(cx, &key, String::new());
                restore.typed.clone()
            };
            if matches!(
                self.view.route(),
                Route::Draft { draft_id: current } if current == &restore.draft_id
            ) && let Some(composer) = self.drafts.composer.clone()
            {
                self.drafts.text_check = text_check(&final_text);
                composer.update(cx, |composer, cx| composer.set_text(&final_text, cx));
            }
            if !typed_empty {
                self.push_first_send_notice(
                    &restore.notice_id,
                    &restore.original,
                    false,
                    NoticeCause::SendRefused {
                        reason: crate::first_send_texts::FIRST_SEND_UNKNOWN_THREAD_REASON
                            .to_string(),
                    },
                    cx,
                );
            }
        }
        set_drafts(cx, next.drafts);
        cx.notify();
    }

    fn apply_saved_text_effect(&mut self, effect: SavedTextEffect, cx: &mut Context<Self>) {
        match effect {
            SavedTextEffect::PutInComposer { key, text } => {
                if self.current_thread_key().as_ref() == Some(&key)
                    && let Some(composer) = self.drafts.composer.clone()
                {
                    self.composer.text_check = text_check(&text);
                    composer.update(cx, |composer, cx| composer.set_text(&text, cx));
                }
            }
            SavedTextEffect::OfferInNotice {
                key,
                message_id,
                text,
            } => {
                if self.current_thread_key().as_ref() != Some(&key) {
                    return;
                }
                let id = format!("{RECOVERED_COPY_PREFIX}{message_id}");
                self.composer
                    .notice_copies
                    .insert(id.clone(), (key, message_id));
                let notice = Notice::until_removed(
                    id,
                    NoticeKind::Error,
                    composer_texts::recovered_copy_notice_text(),
                )
                .with_copy(text);
                self.push_notice(notice, cx);
            }
        }
    }

    pub(crate) fn observe_thread_area_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if width <= 0.0 || (width - self.composer.area_width).abs() <= f32::EPSILON {
            return;
        }
        self.composer.area_width = width;
        cx.notify();
    }

    pub(crate) fn thread_composer_element(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let input = self.thread_composer_input(window, cx)?;
        let button = self.composer_action_button(&input, theme, cx);
        Some(render_thread_composer(theme, input, button))
    }

    fn composer_action_button(
        &mut self,
        input: &ThreadComposerInput,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(stop) = input.stop_button.clone() {
            let run_id = stop.run_id.clone();
            let click = cx.listener(
                move |this: &mut MainWindow, event: &ClickEvent, window, cx| {
                    if event.click_count() > 1 {
                        return;
                    }
                    this.handle_stop_click(run_id.clone(), window, cx);
                },
            );
            return crate::stop_line_view::render_composer_stop_button(
                theme,
                &stop,
                &self.composer.send_focus,
                click,
            )
            .into_any_element();
        }
        let click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.handle_send_click(window, cx)
        });
        send_button(
            theme,
            input.enabled,
            input.disabled_reason.clone(),
            &self.composer.send_focus,
            click,
        )
        .into_any_element()
    }

    fn thread_composer_input(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<ThreadComposerInput> {
        if !matches!(self.view.route(), Route::Thread { .. }) {
            return None;
        }
        let composer = self.drafts.composer.clone()?;
        let window_width = window.viewport_size().width.as_f32();
        let area_width = if self.composer.area_width > 0.0 {
            self.composer.area_width
        } else {
            window_width
        };
        let composer_width = column_layout(window_width, area_width).width;
        composer.update(cx, |composer, cx| composer.set_width(composer_width, cx));
        let (enabled, disabled_reason, limit_notice) = self.thread_send_controls();
        Some(ThreadComposerInput {
            composer,
            composer_width,
            enabled,
            disabled_reason,
            limit_notice,
            banner: self.notice_view.clone(),
            stop_button: self.composer_stop_button(),
            send_focus: self.composer.send_focus.clone(),
            on_area_width: cx.weak_entity(),
        })
    }

    fn thread_send_controls(&self) -> (bool, Option<String>, Option<String>) {
        let pending = self
            .current_thread_key()
            .and_then(|key| self.composer.machines.get(&key))
            .is_some_and(SendMachine::is_sending);
        let connected = self.state.connection.state == raktar_client::ConnectionState::Connected;
        let chosen_provider = self
            .view
            .route()
            .thread_id()
            .and_then(|thread_id| thread_provider(self.view.catalog(), thread_id));
        let providers = ProviderData::from_environment(&self.environment);
        let blocker = send_blocker_from_check(
            self.composer.text_check,
            connected,
            provider_available(providers.view(), true, false, chosen_provider),
        );
        let limit_notice = match blocker {
            Some(SendBlocker::TooLong { excess }) => Some(composer_texts::too_long_notice(excess)),
            _ => None,
        };
        let (enabled, disabled_reason) = if pending {
            (
                false,
                Some(composer_texts::SEND_DISABLED_PENDING.to_string()),
            )
        } else {
            (
                blocker.is_none(),
                blocker.map(composer_texts::send_disabled_reason),
            )
        };
        (enabled, disabled_reason, limit_notice)
    }

    pub(crate) fn current_thread_key(&self) -> Option<ThreadTextKey> {
        match self.view.route() {
            Route::Thread {
                environment_id,
                thread_id,
            } => Some(thread_text_key(environment_id, thread_id)),
            Route::Home | Route::Draft { .. } | Route::Unknown => None,
        }
    }
}

fn composer_modifiers(modifiers: gpui::Modifiers) -> KeyModifiers {
    KeyModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
        function: modifiers.function,
    }
}

pub(crate) fn render_limit_notice(theme: &Theme, text: String) -> Stateful<Div> {
    div()
        .id(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
        .debug_selector(|| composer_texts::COMPOSER_LIMIT_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.danger))
        .child(text)
}

fn render_thread_composer(theme: &Theme, input: ThreadComposerInput, button: AnyElement) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .w(px(input.composer_width))
        .gap(px(CONTENT_GAP))
        .flex_none();
    if let Some(banner) = input.banner {
        column = column.child(div().w_full().child(banner));
    }
    if let Some(text) = input.limit_notice {
        column = column.child(render_limit_notice(theme, text));
    }
    column = column.child(input.composer).child(send_row(button));
    let area_target = input.on_area_width;
    div()
        .flex()
        .flex_col()
        .w_full()
        .flex_none()
        .items_center()
        .child(div().w_full().h(px(0.0)))
        .child(column)
        .child(div().w_full().h(px(CONTENT_GAP)))
        .on_children_prepainted(move |bounds, _window, cx| {
            let width = bounds
                .iter()
                .map(|bounds| bounds.size.width.as_f32())
                .fold(0.0, f32::max);
            if width > 0.0 {
                let _ =
                    area_target.update(cx, |view, cx| view.observe_thread_area_width(width, cx));
            }
        })
}

fn send_row(button: AnyElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .w_full()
        .child(button)
}

pub(crate) fn render_send_controls_row(
    theme: &Theme,
    enabled: bool,
    disabled_reason: Option<String>,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    send_row(send_button(theme, enabled, disabled_reason, focus, click).into_any_element())
}

fn send_button(
    theme: &Theme,
    enabled: bool,
    disabled_reason: Option<String>,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id("composer-send")
        .debug_selector(|| "composer-send".to_string())
        .role(Role::Button)
        .aria_label(composer_texts::SEND_ARIA_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY));
    if enabled {
        button = button
            .track_focus(focus)
            .tab_stop(true)
            .text_color(rgb(theme.palette.foreground))
            .on_click(click);
    } else {
        if let Some(reason) = disabled_reason {
            button = button.aria_description(reason);
        }
        button = button.text_color(rgb(theme.palette.muted_foreground));
    }
    button.child(composer_texts::SEND_LABEL)
}
