//! GPUI view of the sidebar thread list for spec 09 B1 to B18 and E13 to E15.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, HoverListenerMode, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Role, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Task, UniformListScrollHandle, Window,
    canvas, div, px, rgb, uniform_list,
};
use jiff::Timestamp;

use crate::a11y_label::as_accessible_label;
use crate::app_lifecycle::{fatal_shown, thread_texts_revision, with_drafts, with_sidebar_visits};
use crate::catalog_data::ThreadRow;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, window_focus_origin, with_control_hint,
};
use crate::draft_rows_view::DraftRowsView;
use crate::main_window::MainWindow;
use crate::new_thread::{NewThread, new_thread_allowed, new_thread_project_id};
use crate::route_view::Route;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::shortcuts::{Platform, effective_new_thread_chords, shortcut_label};
use crate::sidebar_discard_host::{DiscardControlKind, render_thread_draft_mark};
use crate::sidebar_scroll::SidebarScrollState;
use crate::sidebar_view::{SIDEBAR_LIST_ID, SidebarContent};
use crate::texts;
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, SIDEBAR_DISCARD_GAP, SIDEBAR_OPEN_BAR_WIDTH,
    SIDEBAR_PART_PADDING_X, SIDEBAR_PART_PADDING_Y, SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT,
    SIDEBAR_ROW_PADDING_X, SIDEBAR_STATUS_FONT_SIZE, TEXT_SIZE_BODY, Theme,
};
use crate::thread_list_model::{
    EVERY_SECOND, ThreadList, ThreadListInput, ThreadListKey, ThreadListRow, ThreadListTick,
    build_thread_list,
};
use crate::thread_rename_model::RenameTarget;

pub const SIDEBAR_NEW_THREAD_ID: &str = "sidebar-new-thread";
const THREAD_ROWS_LIST_ID: &str = "thread-list-rows";
pub(crate) const EMPTY_NOTE_ID: &str = "sidebar-empty-note";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListTimer {
    None,
    EverySecond,
    Minute { due_ms: i64 },
}

pub(crate) struct ThreadListView {
    pub(crate) rows: Arc<Vec<ThreadListRow>>,
    pub(crate) drafts: DraftRowsView,
    tick: ThreadListTick,
    list_key: Option<ThreadListKey>,
    visits_revision: u64,
    tick_revision: u64,
    pub(crate) focus_handles: BTreeMap<String, FocusHandle>,
    row_focus_subscriptions: BTreeMap<String, RowFocusSubscriptions>,
    pub(crate) row_focus_from_pointer: Option<String>,
    new_thread_focus: FocusHandle,
    pub(crate) scroll_handle: UniformListScrollHandle,
    pub(crate) scroll: SidebarScrollState,
    timer: Option<Task<()>>,
    timer_kind: ListTimer,
    timer_generation: u64,
}

struct RowFocusSubscriptions {
    _focus_in: Subscription,
    _blur: Subscription,
}

impl ThreadListView {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        let scroll_handle = UniformListScrollHandle::new();
        let scroll = SidebarScrollState::new(scroll_handle.clone(), cx);
        Self {
            rows: Arc::new(Vec::new()),
            drafts: DraftRowsView::new(),
            tick: ThreadListTick::None,
            list_key: None,
            visits_revision: 0,
            tick_revision: 0,
            focus_handles: BTreeMap::new(),
            row_focus_subscriptions: BTreeMap::new(),
            row_focus_from_pointer: None,
            new_thread_focus: control_focus_handle(cx),
            scroll_handle,
            scroll,
            timer: None,
            timer_kind: ListTimer::None,
            timer_generation: 0,
        }
    }

    pub(crate) fn bump_visits_revision(&mut self) {
        self.visits_revision = self.visits_revision.wrapping_add(1);
    }
}

pub fn thread_row_id(thread_id: &str) -> String {
    format!("thread-row:{thread_id}")
}

impl MainWindow {
    pub fn thread_row_focus_handle(&self, thread_id: &str) -> Option<FocusHandle> {
        self.thread_list
            .focus_handles
            .get(&thread_row_id(thread_id))
            .cloned()
    }

    pub(crate) fn is_sidebar_row_focus_from_key(&self, handle: &FocusHandle) -> bool {
        self.thread_list.focus_handles.iter().any(|(id, row)| {
            row == handle && self.thread_list.row_focus_from_pointer.as_deref() != Some(id.as_str())
        })
    }

    pub fn new_thread_button_focus(&self) -> &FocusHandle {
        &self.thread_list.new_thread_focus
    }

    pub(crate) fn render_sidebar_content(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> SidebarContent {
        self.update_thread_list(cx);
        self.sync_thread_list_timer(cx);
        let header = self.render_sidebar_header(theme, window, cx);
        let list = self.render_sidebar_list(theme, cx);
        let footer_extra = self.render_sidebar_undo_control(theme, window, cx);
        SidebarContent {
            header,
            list,
            footer_extra,
        }
    }

    fn render_sidebar_header(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chords = effective_new_thread_chords(self.environment.keyboard_bindings());
        let labels: Vec<String> = chords
            .iter()
            .map(|chord| shortcut_label(chord, Platform::current()))
            .collect();
        let tooltip =
            texts::sidebar_tooltip_text(texts::SIDEBAR_NEW_THREAD_LABEL, &labels.join(", "));
        let enabled = self.new_thread_enabled(cx);
        let focus = self.thread_list.new_thread_focus.clone();
        let origin = window_focus_origin(window, cx);
        let mut button = with_control_hint(
            div()
                .id(SIDEBAR_NEW_THREAD_ID)
                .debug_selector(|| SIDEBAR_NEW_THREAD_ID.to_string())
                .role(Role::Button)
                .aria_label(texts::SIDEBAR_NEW_THREAD_LABEL)
                .flex()
                .items_center()
                .justify_center()
                .px(px(CONTROL_PADDING_X))
                .py(px(CONTROL_PADDING_Y))
                .border_1()
                .border_color(rgb(theme.palette.border))
                .rounded_sm()
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.foreground))
                .child(texts::SIDEBAR_NEW_THREAD_LABEL),
            SIDEBAR_NEW_THREAD_ID,
            tooltip.clone(),
            Some(&focus),
            enabled,
        );
        let disabled_reason = (!enabled).then(|| format!("{tooltip}, {DISABLED_DESCRIPTION}"));
        if enabled {
            button = button.aria_description(tooltip).on_click(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.on_new_thread_action(&NewThread, window, cx);
                },
            ));
        }
        let look = ControlLook::button(theme.palette, origin, enabled)
            .with_disabled_reason(disabled_reason);
        apply_control_look(button, Some(&focus), look).into_any_element()
    }

    pub(crate) fn new_thread_enabled(&self, cx: &Context<Self>) -> bool {
        let modal_open = {
            let parts = self.open_parts.read(cx);
            let overlay_only = self.frame.overlay_open() && parts.len() == 1;
            !parts.is_empty() && !overlay_only
        };
        let project_id = with_drafts(cx, |drafts| {
            new_thread_project_id(self.view.route(), self.view.catalog(), drafts)
        })
        .flatten();
        new_thread_allowed(
            self.app_shown,
            fatal_shown(cx),
            modal_open,
            project_id.is_some(),
        )
    }

    fn render_sidebar_list(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let row_count = self.sidebar_list_len();
        let content: AnyElement = if row_count == 0 {
            as_accessible_label(div().id(EMPTY_NOTE_ID), texts::SIDEBAR_LIST_PLACEHOLDER)
                .px(px(SIDEBAR_PART_PADDING_X))
                .py(px(SIDEBAR_PART_PADDING_Y))
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(texts::SIDEBAR_LIST_PLACEHOLDER)
                .into_any_element()
        } else {
            uniform_list(
                THREAD_ROWS_LIST_ID,
                row_count,
                cx.processor(
                    |view: &mut MainWindow, range: Range<usize>, window: &mut Window, cx| {
                        view.render_thread_rows(range, window, cx)
                    },
                ),
            )
            .debug_selector(|| THREAD_ROWS_LIST_ID.to_string())
            .track_scroll(&self.thread_list.scroll_handle)
            .h_full()
            .w_full()
            .into_any_element()
        };
        let mut list = div()
            .id(SIDEBAR_LIST_ID)
            .debug_selector(|| SIDEBAR_LIST_ID.to_string())
            .role(Role::List)
            .aria_label(texts::SIDEBAR_LIST_ARIA_LABEL)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .on_key_down(cx.listener(MainWindow::on_sidebar_scroll_key_down))
            .child(content);
        if row_count > 0 {
            list = list.child(self.thread_list.scroll.bar.clone());
        }
        list.into_any_element()
    }

    fn render_thread_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        range
            .map(|index| self.render_sidebar_list_row(index, window, cx))
            .collect()
    }

    pub(crate) fn render_thread_row(
        &mut self,
        row: &ThreadListRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(field) = self.render_sidebar_rename_row(&row.thread_id, window, cx) {
            return div()
                .id(format!("thread-row-rename:{}", row.thread_id))
                .flex()
                .items_center()
                .h(px(SIDEBAR_ROW_HEIGHT))
                .w_full()
                .px(px(SIDEBAR_ROW_PADDING_X))
                .child(field)
                .into_any_element();
        }
        let theme = crate::main_window::current_theme(cx);
        let row_key = thread_row_id(&row.thread_id);
        let handle = self.sidebar_row_focus(row_key.clone(), window, cx);
        let can_discard = self.can_discard_thread_row(&row.thread_id, row.mark.has_draft);
        let show_discard =
            can_discard && self.should_show_discard_control(&row_key, &handle, window);
        let mut button = self.thread_row_element(row, &handle, show_discard, &theme, window, cx);
        button = attach_title(button, row);
        if row.mark.has_draft {
            button = button.child(render_thread_draft_mark(&row.thread_id, &theme));
        }
        button = attach_status_slot(button, row, &theme);
        let discard = show_discard.then(|| {
            self.render_row_discard_control(
                row_key.clone(),
                DiscardControlKind::Thread(row.thread_id.clone()),
                &theme,
                window,
                cx,
            )
        });
        let mut wrapper = self.thread_row_wrapper(row, &row_key, &theme, cx);
        if show_discard {
            wrapper = wrapper.pr(px(SIDEBAR_ROW_PADDING_X));
        }
        if row.mark.open {
            wrapper = wrapper
                .bg(rgb(theme.palette.selection_background))
                .relative()
                .child(thread_open_bar(&theme));
        }
        wrapper.child(button).children(discard).into_any_element()
    }

    fn thread_row_wrapper(
        &self,
        row: &ThreadListRow,
        row_key: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover_key = row_key.to_string();
        let press_row = row_key.to_string();
        let hover_bg = theme.palette.hover_background;
        let wrapper = div()
            .id(format!("thread-row-wrap:{}", row.thread_id))
            .relative()
            .flex()
            .items_center()
            .h(px(SIDEBAR_ROW_HEIGHT))
            .w_full()
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(hover_bg)))
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                this.set_sidebar_row_hovered(hover_key.clone(), *hovered, cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                    this.thread_list.row_focus_from_pointer = Some(press_row.clone());
                    cx.notify();
                }),
            );
        self.attach_thread_row_actions(wrapper, &row.thread_id, cx)
    }

    fn attach_thread_row_actions(
        &self,
        wrapper: Stateful<Div>,
        thread_id: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let click_thread = thread_id.to_string();
        let right_thread = thread_id.to_string();
        let key_thread = thread_id.to_string();
        let bounds_thread = thread_id.to_string();
        let bounds_store = self.row_menu.row_bounds_store();
        wrapper
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_row_menu_at_pointer(right_thread.clone(), event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !event.is_keyboard() && event.click_count() >= 2 {
                    this.start_thread_rename(&click_thread, RenameTarget::SidebarRow, window, cx);
                } else {
                    this.open_sidebar_thread(click_thread.clone(), window, cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                this.handle_thread_row_key_down(&key_thread, event, window, cx);
            }))
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        bounds_store
                            .borrow_mut()
                            .insert(bounds_thread.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }

    fn thread_row_element(
        &mut self,
        row: &ThreadListRow,
        handle: &FocusHandle,
        has_discard: bool,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row_id = thread_row_id(&row.thread_id);
        let debug_id = row_id.clone();
        let click_thread = row.thread_id.clone();
        let origin = window_focus_origin(window, cx);
        let right_pad = if has_discard {
            SIDEBAR_DISCARD_GAP
        } else {
            SIDEBAR_ROW_PADDING_X
        };
        let element = div()
            .id(row_id.clone())
            .accessibility_id(row_id)
            .debug_selector(move || debug_id.clone())
            .role(Role::Button)
            .aria_label(row.screen_reader_name.clone())
            .aria_selected(row.mark.open)
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .items_center()
            .gap(px(SIDEBAR_ROW_GAP))
            .h_full()
            .pl(px(SIDEBAR_ROW_PADDING_X))
            .pr(px(right_pad))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if !event.is_keyboard() && event.click_count() >= 2 {
                    this.start_thread_rename(&click_thread, RenameTarget::SidebarRow, window, cx);
                } else {
                    this.open_sidebar_thread(click_thread.clone(), window, cx);
                }
            }));
        apply_control_look(
            element,
            Some(handle),
            ControlLook::row(theme.palette, origin, true),
        )
    }

    pub(crate) fn sidebar_row_focus(
        &mut self,
        row_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        if let Some(handle) = self.thread_list.focus_handles.get(&row_key) {
            return handle.clone();
        }
        let handle = control_focus_handle(cx);
        let focus_in = cx.on_focus_in(&handle, window, |_this, _window, cx| {
            cx.notify();
        });
        let leave_id = row_key.clone();
        let blur = cx.on_blur(&handle, window, move |this, window, cx| {
            if !window.is_window_active() {
                return;
            }
            if this.thread_list.row_focus_from_pointer.as_deref() == Some(leave_id.as_str()) {
                this.thread_list.row_focus_from_pointer = None;
            }
            cx.notify();
        });
        self.thread_list
            .focus_handles
            .insert(row_key.clone(), handle.clone());
        self.thread_list.row_focus_subscriptions.insert(
            row_key,
            RowFocusSubscriptions {
                _focus_in: focus_in,
                _blur: blur,
            },
        );
        handle
    }

    fn open_sidebar_thread(
        &mut self,
        thread_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let environment_id = self.state.connection.identity.clone().unwrap_or_default();
        self.open_route(
            Route::Thread {
                environment_id,
                thread_id,
            },
            window,
            cx,
        );
    }

    fn build_list_for(
        &self,
        cx: &Context<Self>,
        rows: &[ThreadRow],
        connection: raktar_client::ConnectionState,
        open_thread: Option<&str>,
        now: Timestamp,
    ) -> ThreadList {
        let draft_threads = self.draft_threads_for_current_env(open_thread, cx);
        let result = with_sidebar_visits(cx, |saved_visits| {
            build_thread_list(ThreadListInput {
                rows,
                connection,
                open_thread,
                saved_visits,
                draft_threads: &draft_threads,
                now,
            })
        });
        match result {
            Some(list) => list,
            None => {
                let empty = BTreeMap::new();
                build_thread_list(ThreadListInput {
                    rows,
                    connection,
                    open_thread,
                    saved_visits: &empty,
                    draft_threads: &draft_threads,
                    now,
                })
            }
        }
    }

    pub(crate) fn update_thread_list(&mut self, cx: &mut Context<Self>) -> ThreadListTick {
        let anchor = self.thread_list_scroll_anchor();
        self.update_draft_rows(cx);
        let rows = self.view.catalog().threads.clone();
        let connection = self.state.connection.state;
        let open_thread = self.view.route().thread_id();
        let key = ThreadListKey {
            rows: Arc::clone(&rows),
            connection,
            open_thread: open_thread.map(str::to_string),
            visits_revision: self.thread_list.visits_revision,
            tick_revision: self.thread_list.tick_revision,
            drafts_revision: self.thread_list.drafts.revision(),
            thread_texts_revision: thread_texts_revision(cx),
        };
        if self.thread_list.list_key.as_ref() == Some(&key) {
            return self.thread_list.tick;
        }
        let now = crate::system_clock::current_timestamp(cx);
        let list = self.build_list_for(cx, &rows, connection, open_thread, now);
        self.prune_removed_thread_row_state(&list);
        let ThreadList {
            rows: model_rows,
            tick,
        } = list;
        self.thread_list.rows = Arc::new(model_rows);
        self.thread_list.tick = tick;
        self.thread_list.list_key = Some(key);
        if self.sidebar_list_len() == 0 {
            self.cancel_sidebar_scroll_drag(cx);
        }
        self.restore_thread_list_scroll(anchor);
        tick
    }

    fn prune_removed_thread_row_state(&mut self, list: &ThreadList) {
        let ids: BTreeSet<String> = list
            .rows
            .iter()
            .map(|row| thread_row_id(&row.thread_id))
            .chain(self.thread_list.drafts.row_keys())
            .collect();
        if let Some(key) = self.thread_list.row_focus_from_pointer.as_deref()
            && !ids.contains(key)
        {
            self.thread_list.row_focus_from_pointer = None;
        }
        self.thread_list
            .focus_handles
            .retain(|id, _| ids.contains(id));
        self.thread_list
            .row_focus_subscriptions
            .retain(|id, _| ids.contains(id));
        self.prune_discard_handles(&ids);
    }

    fn desired_timer(&self) -> ListTimer {
        list_timer_kind(self.thread_list.tick)
    }

    fn sync_thread_list_timer(&mut self, cx: &mut Context<Self>) {
        let desired = self.desired_timer();
        if desired == ListTimer::None {
            self.thread_list.timer = None;
            self.thread_list.timer_kind = ListTimer::None;
            self.thread_list.timer_generation = self.thread_list.timer_generation.wrapping_add(1);
            return;
        }
        if desired == self.thread_list.timer_kind && self.thread_list.timer.is_some() {
            return;
        }
        self.start_thread_list_timer(desired, cx);
    }

    fn start_thread_list_timer(&mut self, kind: ListTimer, cx: &mut Context<Self>) {
        self.thread_list.timer_kind = kind;
        self.thread_list.timer_generation = self.thread_list.timer_generation.wrapping_add(1);
        let generation = self.thread_list.timer_generation;
        let mut delay = timer_delay(kind, crate::system_clock::current_timestamp(cx));
        self.thread_list.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                let next = this.update(cx, |view, cx| {
                    if view.thread_list.timer_generation != generation {
                        return None;
                    }
                    view.thread_list.tick_revision = view.thread_list.tick_revision.wrapping_add(1);
                    view.update_thread_list(cx);
                    let next_kind = view.desired_timer();
                    view.thread_list.timer_kind = next_kind;
                    cx.notify();
                    if next_kind == ListTimer::None {
                        None
                    } else {
                        Some(timer_delay(
                            next_kind,
                            crate::system_clock::current_timestamp(cx),
                        ))
                    }
                });
                match next {
                    Ok(Some(next_delay)) if !next_delay.is_zero() => delay = next_delay,
                    Ok(Some(_)) => delay = Duration::from_millis(1),
                    _ => break,
                }
            }
        }));
    }
}

fn thread_open_bar(theme: &Theme) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .bottom(px(0.0))
        .w(px(SIDEBAR_OPEN_BAR_WIDTH))
        .bg(rgb(theme.palette.accent))
}

pub fn thread_row_title_id(thread_id: &str) -> String {
    format!("thread-row-title:{thread_id}")
}

fn attach_title(element: Stateful<Div>, row: &ThreadListRow) -> Stateful<Div> {
    let id = thread_row_title_id(&row.thread_id);
    let debug_id = id.clone();
    element.child(
        div()
            .id(id)
            .debug_selector(move || debug_id.clone())
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .child(row.title.clone()),
    )
}

fn attach_status_slot(element: Stateful<Div>, row: &ThreadListRow, theme: &Theme) -> Stateful<Div> {
    let mut pieces = Vec::new();
    if row.mark.pending_request {
        pieces.push(texts::THREAD_ROW_PENDING_REQUEST.to_string());
    }
    if let Some(label) = &row.label {
        pieces.push(label.clone());
    }
    if let Some(time_text) = &row.time_text {
        pieces.push(time_text.clone());
    }
    if pieces.is_empty() {
        return element;
    }
    let color = if row.mark.pending_request {
        theme.palette.accent
    } else if row.label.as_deref() == Some(texts::THREAD_ROW_LABEL_FAILED) {
        theme.palette.danger
    } else {
        theme.palette.muted_foreground
    };
    element.child(
        div()
            .flex_none()
            .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
            .text_color(rgb(color))
            .child(pieces.join(" ")),
    )
}

fn list_timer_kind(tick: ThreadListTick) -> ListTimer {
    match tick {
        ThreadListTick::None => ListTimer::None,
        ThreadListTick::EverySecond => ListTimer::EverySecond,
        ThreadListTick::Minute { due_ms } => ListTimer::Minute { due_ms },
    }
}

fn timer_delay(kind: ListTimer, now: Timestamp) -> Duration {
    match kind {
        ListTimer::None => Duration::ZERO,
        ListTimer::EverySecond => EVERY_SECOND,
        ListTimer::Minute { due_ms } => {
            let now_ms = now.as_millisecond();
            let delay_ms = due_ms.saturating_sub(now_ms).max(0);
            Duration::from_millis(u64::try_from(delay_ms).unwrap_or(0))
        }
    }
}
