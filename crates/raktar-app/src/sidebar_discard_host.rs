//! GPUI wiring, timer and controls for sidebar discard and undo.
//! Spec 09 B70 to B72, A36, A39, spec 14 B161, B166 and spec 08 B38.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Role, ScrollStrategy, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, div, px, rgb,
};
use raktar_client::CatalogPhase;

use crate::app_lifecycle::{local_state, set_drafts, set_thread_text, with_thread_texts};
use crate::composer_model::text_check;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, record_keyboard_focus_step,
    window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::draft_rows_view::draft_row_id;
use crate::local_state::ThreadTextKey;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeKind};
use crate::route_view::Route;
use crate::send_machine::SendState;
use crate::sidebar_discard_model::{
    DiscardTarget, DiscardUndoState, SidebarFocusAfterDiscard, apply_undo, discard_draft,
    discard_thread_text, expire_undo, focus_after_discard, prune_deleted_thread, prune_environment,
    prune_missing_threads, prune_on_send, thread_can_discard_text, thread_has_draft_mark,
};
use crate::sidebar_discard_texts;
use crate::sidebar_view::sidebar_tooltip_entity;
use crate::system_clock::current_timestamp;
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, SIDEBAR_DISCARD_SIZE, SIDEBAR_STATUS_FONT_SIZE,
    TEXT_SIZE_BODY, Theme,
};
use crate::thread_list_view::thread_row_id;

pub const SIDEBAR_DISCARD_UNDO_ID: &str = "sidebar-discard-undo";
const DRAFT_DISCARD_ID_PREFIX: &str = "draft-discard:";
const THREAD_DISCARD_ID_PREFIX: &str = "thread-discard:";
const THREAD_DRAFT_MARK_ID_PREFIX: &str = "thread-row-draft-mark:";
const MIN_TIMER_DELAY_MS: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiscardControlKind {
    Draft(String),
    Thread(String),
}

struct DiscardButtonSpec {
    control_id: String,
    label: &'static str,
}

struct DiscardFocusSubscriptions {
    _focus_in: Subscription,
    _blur: Subscription,
}

pub(crate) struct SidebarDiscardHost {
    undo: DiscardUndoState,
    hovered_row: Option<String>,
    discard_focus_handles: BTreeMap<String, FocusHandle>,
    discard_focus_subscriptions: BTreeMap<String, DiscardFocusSubscriptions>,
    undo_focus: FocusHandle,
    timer: Option<Task<()>>,
    timer_generation: u64,
    scheduled_deadline_ms: Option<i64>,
}

impl SidebarDiscardHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            undo: DiscardUndoState::new(),
            hovered_row: None,
            discard_focus_handles: BTreeMap::new(),
            discard_focus_subscriptions: BTreeMap::new(),
            undo_focus: control_focus_handle(cx),
            timer: None,
            timer_generation: 0,
            scheduled_deadline_ms: None,
        }
    }
}

pub fn draft_discard_id(draft_id: &str) -> String {
    format!("{DRAFT_DISCARD_ID_PREFIX}{draft_id}")
}

pub fn thread_discard_id(thread_id: &str) -> String {
    format!("{THREAD_DISCARD_ID_PREFIX}{thread_id}")
}

pub fn thread_draft_mark_id(thread_id: &str) -> String {
    format!("{THREAD_DRAFT_MARK_ID_PREFIX}{thread_id}")
}

pub(crate) fn render_thread_draft_mark(thread_id: &str, theme: &Theme) -> AnyElement {
    let id = thread_draft_mark_id(thread_id);
    let debug_id = id.clone();
    div()
        .id(id)
        .debug_selector(move || debug_id.clone())
        .flex_none()
        .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
        .text_color(rgb(theme.palette.accent))
        .child(sidebar_discard_texts::THREAD_DRAFT_MARK)
        .into_any_element()
}

impl MainWindow {
    pub fn discard_undo_timer_active(&self) -> bool {
        self.sidebar_discard.timer.is_some()
    }

    pub fn discard_undo_focus_handle(&self) -> &FocusHandle {
        &self.sidebar_discard.undo_focus
    }

    pub fn draft_discard_focus_handle(&self, draft_id: &str) -> Option<FocusHandle> {
        self.sidebar_discard
            .discard_focus_handles
            .get(&draft_row_id(draft_id))
            .cloned()
    }

    pub fn thread_discard_focus_handle(&self, thread_id: &str) -> Option<FocusHandle> {
        self.sidebar_discard
            .discard_focus_handles
            .get(&thread_row_id(thread_id))
            .cloned()
    }

    pub fn discard_undo_count(&self) -> usize {
        self.sidebar_discard.undo.count()
    }

    pub(crate) fn set_sidebar_row_hovered(
        &mut self,
        row_key: String,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if hovered {
            if self.sidebar_discard.hovered_row.as_deref() != Some(row_key.as_str()) {
                self.sidebar_discard.hovered_row = Some(row_key);
                cx.notify();
            }
        } else if self.sidebar_discard.hovered_row.as_deref() == Some(row_key.as_str()) {
            self.sidebar_discard.hovered_row = None;
            cx.notify();
        }
    }

    pub(crate) fn should_show_discard_control(
        &self,
        row_key: &str,
        row_handle: &FocusHandle,
        window: &Window,
    ) -> bool {
        if self.sidebar_discard.hovered_row.as_deref() == Some(row_key) {
            return true;
        }
        if row_handle.is_focused(window)
            && self.thread_list.row_focus_from_pointer.as_deref() != Some(row_key)
        {
            return true;
        }
        self.sidebar_discard
            .discard_focus_handles
            .get(row_key)
            .is_some_and(|handle| handle.is_focused(window))
    }

    pub(crate) fn prune_discard_handles(&mut self, active_row_keys: &BTreeSet<String>) {
        if let Some(hovered) = self.sidebar_discard.hovered_row.as_deref()
            && !active_row_keys.contains(hovered)
        {
            self.sidebar_discard.hovered_row = None;
        }
        self.sidebar_discard
            .discard_focus_handles
            .retain(|key, _| active_row_keys.contains(key));
        self.sidebar_discard
            .discard_focus_subscriptions
            .retain(|key, _| active_row_keys.contains(key));
    }

    pub(crate) fn draft_threads_for_current_env(
        &self,
        open_thread: Option<&str>,
        cx: &Context<Self>,
    ) -> BTreeSet<String> {
        let Some(env_id) = self.state.connection.identity.as_deref() else {
            return BTreeSet::new();
        };
        with_thread_texts(cx, |texts| {
            let Some(threads) = texts.environments.get(env_id) else {
                return BTreeSet::new();
            };
            threads
                .keys()
                .filter(|thread_id| {
                    let key = ThreadTextKey::new(env_id, (*thread_id).clone());
                    let is_open = open_thread == Some(thread_id.as_str());
                    thread_has_draft_mark(texts, &key, is_open)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
    }

    pub(crate) fn can_discard_thread_row(&self, thread_id: &str, has_draft_mark: bool) -> bool {
        let Some(env_id) = self.state.connection.identity.as_deref() else {
            return false;
        };
        let key = ThreadTextKey::new(env_id, thread_id);
        thread_can_discard_text(has_draft_mark, self.thread_text_is_sending(&key))
    }

    pub(crate) fn sidebar_row_can_discard(&self, row_key: &str) -> bool {
        if row_key.starts_with("draft-row:") {
            return true;
        }
        let Some(thread_id) = row_key.strip_prefix("thread-row:") else {
            return false;
        };
        if self.thread_rename.is_editing(
            thread_id,
            crate::thread_rename_model::RenameTarget::SidebarRow,
        ) {
            return false;
        }
        self.thread_list
            .rows
            .iter()
            .find(|row| row.thread_id == thread_id)
            .is_some_and(|row| self.can_discard_thread_row(thread_id, row.mark.has_draft))
    }

    pub(crate) fn discard_row_key_for_handle(&self, handle: &FocusHandle) -> Option<String> {
        self.sidebar_discard
            .discard_focus_handles
            .iter()
            .find(|(_, candidate)| *candidate == handle)
            .map(|(row_key, _)| row_key.clone())
    }

    pub(crate) fn discard_undo_focus_if_rendered(&self, window: &Window) -> Option<FocusHandle> {
        (!self.sidebar_discard.undo.is_empty()
            && self.sidebar_discard.undo_focus.is_rendered(window))
        .then(|| self.sidebar_discard.undo_focus.clone())
    }

    pub(crate) fn render_row_discard_control(
        &mut self,
        row_key: String,
        kind: DiscardControlKind,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self.discard_control_focus(row_key, window, cx);
        let origin = window_focus_origin(window, cx);
        let (control_id, label) = discard_control_identity(&kind);
        let spec = DiscardButtonSpec { control_id, label };
        let click_kind = kind;
        render_discard_button_shell(
            spec,
            &handle,
            theme,
            origin,
            cx.listener(
                move |this: &mut MainWindow, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    let by_key = event.is_keyboard();
                    match &click_kind {
                        DiscardControlKind::Draft(draft_id) => {
                            this.discard_sidebar_draft(draft_id.clone(), by_key, window, cx);
                        }
                        DiscardControlKind::Thread(thread_id) => {
                            this.discard_sidebar_thread_text(thread_id.clone(), by_key, window, cx);
                        }
                    }
                },
            ),
        )
    }

    pub(crate) fn render_sidebar_undo_control(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now_ms = current_timestamp(cx).as_millisecond();
        let remaining = self.sidebar_discard.undo.remaining_ms(now_ms)?;
        if remaining == 0 || self.sidebar_discard.undo.is_empty() {
            return None;
        }
        let count = self.sidebar_discard.undo.count();
        let label = sidebar_discard_texts::undo_button_label(count);
        let aria_label = sidebar_discard_texts::undo_aria_label(count);
        let focus = self.sidebar_discard.undo_focus.clone();
        let origin = window_focus_origin(window, cx);
        Some(render_undo_button_shell(
            theme,
            &focus,
            origin,
            label,
            aria_label,
            cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.undo_sidebar_discard(window, cx);
            }),
        ))
    }

    pub(crate) fn discard_sidebar_draft(
        &mut self,
        draft_id: String,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_before = self.ordered_sidebar_row_keys();
        let row_key = draft_row_id(&draft_id);
        let Some(state) = local_state(cx) else {
            return;
        };
        let open_draft = self.view.route().draft_id().map(str::to_string);
        let is_sending = self.draft_machine_sending(&draft_id);
        let now_ms = current_timestamp(cx).as_millisecond();
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        let outcome = discard_draft(
            state,
            undo,
            &draft_id,
            open_draft.as_deref(),
            is_sending,
            now_ms,
        );
        self.sidebar_discard.undo = outcome.undo;
        self.sync_discard_undo_timer(cx);
        if !outcome.discarded {
            return;
        }
        self.clear_hovered_row(&row_key);
        set_drafts(cx, outcome.state.drafts);
        if outcome.open_draft_discarded {
            self.replace_route(Route::Home, window, cx);
            if by_key {
                self.drafts.focus_pending = false;
            }
        }
        if by_key {
            self.focus_after_keyboard_discard(&rows_before, &row_key, true, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn discard_sidebar_thread_text(
        &mut self,
        thread_id: String,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(environment_id) = self.state.connection.identity.clone() else {
            return;
        };
        let key = ThreadTextKey::new(environment_id, thread_id.clone());
        let rows_before = self.ordered_sidebar_row_keys();
        let row_key = thread_row_id(&thread_id);
        let Some(state) = local_state(cx) else {
            return;
        };
        let open_thread = self.current_thread_key();
        let is_sending = self.thread_text_is_sending(&key);
        let now_ms = current_timestamp(cx).as_millisecond();
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        let outcome =
            discard_thread_text(state, undo, &key, open_thread.as_ref(), is_sending, now_ms);
        self.sidebar_discard.undo = outcome.undo;
        self.sync_discard_undo_timer(cx);
        if !outcome.discarded {
            return;
        }
        set_thread_text(cx, &key, String::new());
        if by_key {
            self.focus_after_keyboard_discard(&rows_before, &row_key, false, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn undo_sidebar_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = local_state(cx) else {
            return;
        };
        let now_ms = current_timestamp(cx).as_millisecond();
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        let outcome = apply_undo(state, undo, now_ms);
        self.sidebar_discard.undo = outcome.undo;
        self.sync_discard_undo_timer(cx);
        if !outcome.restored_draft_ids.is_empty() {
            set_drafts(cx, outcome.state.drafts);
        }
        self.apply_restored_thread_texts(&outcome.restored_thread_texts, window, cx);
        if !outcome.conflicts.is_empty() {
            let text = sidebar_discard_texts::undo_conflict_notice_text(outcome.conflicts.len());
            self.push_notice(
                Notice::timed(
                    sidebar_discard_texts::UNDO_CONFLICT_NOTICE_ID,
                    NoticeKind::Error,
                    text,
                ),
                cx,
            );
        }
        cx.notify();
    }

    pub(crate) fn prune_discard_undo_for_catalog(&mut self, cx: &mut Context<Self>) {
        if self.view.catalog().phase != CatalogPhase::Live {
            return;
        }
        let Some(env_id) = self.state.connection.identity.as_deref() else {
            return;
        };
        let live_ids: BTreeSet<String> = self
            .view
            .catalog()
            .threads
            .iter()
            .map(|row| row.thread_id.clone())
            .collect();
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        self.sidebar_discard.undo = prune_missing_threads(undo, env_id, &live_ids);
        self.sync_discard_undo_timer(cx);
    }

    pub(crate) fn prune_discard_undo_for_deleted_thread(
        &mut self,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(env_id) = self.state.connection.identity.clone() else {
            return;
        };
        let key = ThreadTextKey::new(env_id, thread_id.to_string());
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        self.sidebar_discard.undo = prune_deleted_thread(undo, &key);
        self.sync_discard_undo_timer(cx);
    }

    pub(crate) fn prune_discard_undo_for_environment(
        &mut self,
        old_environment_id: &str,
        cx: &mut Context<Self>,
    ) {
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        self.sidebar_discard.undo = prune_environment(undo, old_environment_id);
        self.sync_discard_undo_timer(cx);
    }

    pub(crate) fn prune_discard_undo_for_send(
        &mut self,
        target: DiscardTarget,
        cx: &mut Context<Self>,
    ) {
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        self.sidebar_discard.undo = prune_on_send(undo, &target);
        self.sync_discard_undo_timer(cx);
    }

    fn apply_restored_thread_texts(
        &mut self,
        restored: &[(ThreadTextKey, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.current_thread_key();
        for (key, text) in restored {
            set_thread_text(cx, key, text.clone());
            if current.as_ref() == Some(key)
                && let Some(composer) = self.drafts.composer.clone()
            {
                let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
                self.composer.text_check = text_check(text);
                composer.update(cx, |composer, cx| composer.set_text(text, cx));
                window.notify_text_input_changed(&handle);
                window.notify_text_selection_changed(&handle);
            }
        }
    }

    fn thread_text_is_sending(&self, key: &ThreadTextKey) -> bool {
        let saving = self
            .composer
            .machines
            .get(key)
            .is_some_and(|machine| matches!(machine.state(), SendState::Saving(_)));
        saving || self.is_thread_declining(key) || self.is_thread_waiting_mode(key)
    }

    pub(crate) fn discard_control_focus(
        &mut self,
        row_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        if let Some(handle) = self.sidebar_discard.discard_focus_handles.get(&row_key) {
            return handle.clone();
        }
        let handle = control_focus_handle(cx);
        let focus_in = cx.on_focus_in(&handle, window, |_this, _window, cx| {
            cx.notify();
        });
        let blur = cx.on_blur(&handle, window, |_this, _window, cx| {
            cx.notify();
        });
        self.sidebar_discard
            .discard_focus_handles
            .insert(row_key.clone(), handle.clone());
        self.sidebar_discard.discard_focus_subscriptions.insert(
            row_key,
            DiscardFocusSubscriptions {
                _focus_in: focus_in,
                _blur: blur,
            },
        );
        handle
    }

    pub(crate) fn ordered_sidebar_row_keys(&self) -> Vec<String> {
        self.thread_list
            .drafts
            .row_keys()
            .chain(
                self.thread_list
                    .rows
                    .iter()
                    .map(|row| thread_row_id(&row.thread_id)),
            )
            .collect()
    }

    fn clear_hovered_row(&mut self, row_key: &str) {
        if self.sidebar_discard.hovered_row.as_deref() == Some(row_key) {
            self.sidebar_discard.hovered_row = None;
        }
    }

    pub(crate) fn focus_after_keyboard_discard(
        &mut self,
        rows_before: &[String],
        discarded_row_key: &str,
        row_removed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.thread_list.row_focus_from_pointer = None;
        match focus_after_discard(rows_before, discarded_row_key, row_removed) {
            SidebarFocusAfterDiscard::Row(target_key) => {
                self.update_thread_list(cx);
                if let Some(index) = self.sidebar_list_index_of_key(&target_key) {
                    self.thread_list
                        .scroll_handle
                        .scroll_to_item_strict(index, ScrollStrategy::Nearest);
                }
                let handle = self.sidebar_row_focus(target_key, window, cx);
                window.focus(&handle, cx);
                record_keyboard_focus_step(window, cx);
            }
            SidebarFocusAfterDiscard::UndoControl => {
                if !self.sidebar_discard.undo.is_empty() {
                    window.focus(&self.sidebar_discard.undo_focus, cx);
                } else {
                    window.focus(&self.settings_ui.sidebar_focus, cx);
                }
                record_keyboard_focus_step(window, cx);
            }
        }
    }

    fn sync_discard_undo_timer(&mut self, cx: &mut Context<Self>) {
        let now_ms = current_timestamp(cx).as_millisecond();
        let undo = std::mem::take(&mut self.sidebar_discard.undo);
        self.sidebar_discard.undo = expire_undo(undo, now_ms);
        let Some(deadline_ms) = self.sidebar_discard.undo.expires_at_ms() else {
            self.stop_discard_undo_timer();
            return;
        };
        if self.sidebar_discard.timer.is_some()
            && self.sidebar_discard.scheduled_deadline_ms == Some(deadline_ms)
        {
            return;
        }
        let delay_ms = self
            .sidebar_discard
            .undo
            .remaining_ms(now_ms)
            .unwrap_or(0)
            .max(i64::try_from(MIN_TIMER_DELAY_MS).unwrap_or(1));
        let delay = Duration::from_millis(u64::try_from(delay_ms).unwrap_or(MIN_TIMER_DELAY_MS));
        self.sidebar_discard.timer_generation =
            self.sidebar_discard.timer_generation.wrapping_add(1);
        let generation = self.sidebar_discard.timer_generation;
        self.sidebar_discard.scheduled_deadline_ms = Some(deadline_ms);
        self.sidebar_discard.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            // The main window closed before the timer fired, so no state remains to update.
            let _ = this.update(cx, |view, cx| {
                view.on_discard_undo_timer(generation, cx);
            });
        }));
    }

    fn on_discard_undo_timer(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.sidebar_discard.timer_generation != generation {
            return;
        }
        self.sidebar_discard.timer = None;
        self.sidebar_discard.scheduled_deadline_ms = None;
        self.sync_discard_undo_timer(cx);
        cx.notify();
    }

    fn stop_discard_undo_timer(&mut self) {
        self.sidebar_discard.timer = None;
        self.sidebar_discard.scheduled_deadline_ms = None;
        self.sidebar_discard.timer_generation =
            self.sidebar_discard.timer_generation.wrapping_add(1);
    }
}

fn discard_control_identity(kind: &DiscardControlKind) -> (String, &'static str) {
    match kind {
        DiscardControlKind::Draft(draft_id) => (
            draft_discard_id(draft_id),
            sidebar_discard_texts::DISCARD_DRAFT_LABEL,
        ),
        DiscardControlKind::Thread(thread_id) => (
            thread_discard_id(thread_id),
            sidebar_discard_texts::DISCARD_THREAD_TEXT_LABEL,
        ),
    }
}

fn render_discard_button_shell(
    spec: DiscardButtonSpec,
    handle: &FocusHandle,
    theme: &Theme,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let debug_id = spec.control_id.clone();
    let tooltip_text = spec.label.to_string();
    let button = div()
        .id(spec.control_id)
        .debug_selector(move || debug_id.clone())
        .role(Role::Button)
        .aria_label(spec.label)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(SIDEBAR_DISCARD_SIZE))
        .h(px(SIDEBAR_DISCARD_SIZE))
        .rounded_sm()
        .border_1()
        .border_color(rgb(theme.palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(click)
        .tooltip(move |_window, cx| sidebar_tooltip_entity(tooltip_text.clone(), cx).into())
        .child(sidebar_discard_texts::DISCARD_SYMBOL);
    apply_control_look(
        button,
        Some(handle),
        ControlLook::button(theme.palette, origin, true),
    )
    .into_any_element()
}

fn render_undo_button_shell(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    label: String,
    aria_label: String,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let button = div()
        .id(SIDEBAR_DISCARD_UNDO_ID)
        .debug_selector(|| SIDEBAR_DISCARD_UNDO_ID.to_string())
        .role(Role::Button)
        .aria_label(aria_label)
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(0.0))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.accent))
        .on_click(click)
        .child(div().min_w(px(0.0)).truncate().child(label));
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
    .into_any_element()
}
