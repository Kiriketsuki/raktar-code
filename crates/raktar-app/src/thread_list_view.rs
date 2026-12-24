//! GPUI view of the sidebar thread list for spec 09 B1 to B18 and E13 to E15.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Role, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Task, UniformListScrollHandle, Window, div, point, px, rgb, uniform_list,
};
use jiff::Timestamp;
use raktar_client::{ClientError, ConnectionState, VisitThreadInput, VisitThreadReply};

use crate::app_lifecycle::{fatal_shown, runtime_now, with_drafts, with_sidebar_visits};
use crate::catalog_data::ThreadRow;
use crate::client_ids::{new_command_id, random_id_source};
use crate::main_window::MainWindow;
use crate::new_thread::{NewThread, new_thread_allowed, new_thread_project_id};
use crate::route_view::Route;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::shortcuts::{Platform, effective_new_thread_chords, shortcut_label};
use crate::sidebar_view::{SIDEBAR_LIST_ID, SidebarContent, sidebar_tooltip_entity};
use crate::texts;
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, SIDEBAR_OPEN_BAR_WIDTH, SIDEBAR_PART_PADDING_X,
    SIDEBAR_PART_PADDING_Y, SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_X,
    SIDEBAR_STATUS_FONT_SIZE, TEXT_SIZE_BODY, Theme,
};
use crate::thread_list_model::{
    EVERY_SECOND, ThreadList, ThreadListInput, ThreadListKey, ThreadListRow, ThreadListTick,
    build_thread_list, effective_last_visit, saved_visit_covered,
};
use crate::thread_visits::{
    PendingVisit, ThreadVisitMarker, ThreadVisits, VisitOutbox, visit_millis_ceil, visit_time_text,
};

pub const SIDEBAR_NEW_THREAD_ID: &str = "sidebar-new-thread";
const THREAD_ROWS_LIST_ID: &str = "thread-list-rows";
const EMPTY_NOTE_ID: &str = "sidebar-empty-note";
const VISIT_FAILED_LOG_EVENT: &str = "thread_visit_failed";
const VISIT_ERROR_START: &str = "start";
const VISIT_ERROR_TIME: &str = "visit-time";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListTimer {
    None,
    EverySecond,
    Minute { due_ms: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreadListTimer {
    list: ListTimer,
    visit_due: Option<Duration>,
}

impl ThreadListTimer {
    const NONE: Self = Self {
        list: ListTimer::None,
        visit_due: None,
    };

    fn is_none(self) -> bool {
        self.list == ListTimer::None && self.visit_due.is_none()
    }
}

pub(crate) struct ThreadListView {
    rows: Arc<Vec<ThreadListRow>>,
    tick: ThreadListTick,
    list_key: Option<ThreadListKey>,
    visits_revision: u64,
    tick_revision: u64,
    focus_handles: BTreeMap<String, FocusHandle>,
    row_focus_subscriptions: BTreeMap<String, RowFocusSubscriptions>,
    row_focus_from_pointer: Option<String>,
    new_thread_focus: FocusHandle,
    scroll_handle: UniformListScrollHandle,
    timer: Option<Task<()>>,
    timer_kind: ThreadListTimer,
    timer_generation: u64,
    visit_thread_id: Option<String>,
    visit_machine: ThreadVisits,
    visit_seen: Option<ThreadVisitMarker>,
    visit_outbox: VisitOutbox,
    visit_focused: bool,
}

struct RowFocusSubscriptions {
    _focus_in: Subscription,
    _blur: Subscription,
}

impl ThreadListView {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            rows: Arc::new(Vec::new()),
            tick: ThreadListTick::None,
            list_key: None,
            visits_revision: 0,
            tick_revision: 0,
            focus_handles: BTreeMap::new(),
            row_focus_subscriptions: BTreeMap::new(),
            row_focus_from_pointer: None,
            new_thread_focus: cx.focus_handle().tab_stop(true),
            scroll_handle: UniformListScrollHandle::new(),
            timer: None,
            timer_kind: ThreadListTimer::NONE,
            timer_generation: 0,
            visit_thread_id: None,
            visit_machine: ThreadVisits::new(),
            visit_seen: None,
            visit_outbox: VisitOutbox::new(),
            visit_focused: false,
        }
    }
}

pub fn thread_row_id(thread_id: &str) -> String {
    format!("thread-row:{thread_id}")
}

impl MainWindow {
    pub fn thread_row_focus_handle(&self, thread_id: &str) -> Option<FocusHandle> {
        self.thread_list.focus_handles.get(thread_id).cloned()
    }

    pub(crate) fn is_sidebar_row_focus_from_key(&self, handle: &FocusHandle) -> bool {
        self.thread_list.focus_handles.iter().any(|(id, row)| {
            row == handle && self.thread_list.row_focus_from_pointer.as_deref() != Some(id.as_str())
        })
    }

    pub fn new_thread_button_focus(&self) -> &FocusHandle {
        &self.thread_list.new_thread_focus
    }

    pub fn thread_list_first_visible_thread(&self) -> Option<String> {
        let offset = self
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .offset();
        let scroll_top = (-offset.y.as_f32()).max(0.0);
        let index = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        self.thread_list
            .rows
            .get(index)
            .map(|row| row.thread_id.clone())
    }

    pub(crate) fn sync_thread_visit_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.is_window_active();
        self.apply_visit_focus(focused, cx);
        cx.notify();
    }

    pub(crate) fn sync_thread_visit(&mut self, focused: Option<bool>, cx: &mut Context<Self>) {
        if let Some(focused) = focused {
            self.apply_visit_focus(focused, cx);
        }
        let next_thread = self.view.route().thread_id().map(str::to_string);
        if next_thread != self.thread_list.visit_thread_id {
            self.open_visit_thread(next_thread, cx);
            return;
        }
        self.observe_visit_row(cx);
    }

    fn apply_visit_focus(&mut self, focused: bool, cx: &mut Context<Self>) {
        if self.thread_list.visit_focused == focused {
            return;
        }
        self.thread_list.visit_focused = focused;
        let Some(thread_id) = self.thread_list.visit_thread_id.clone() else {
            return;
        };
        if !focused {
            self.thread_list.visit_machine = self.thread_list.visit_machine.clone().focus_lost();
            return;
        }
        let last_visit = self.open_row_last_visit(cx);
        let at = runtime_now(&*cx);
        let (machine, visit) = self
            .thread_list
            .visit_machine
            .clone()
            .focus_gained(at, last_visit);
        self.thread_list.visit_machine = machine;
        if let Some(visit) = visit {
            self.deliver_thread_visit(&thread_id, visit, cx);
        }
    }

    fn open_visit_thread(&mut self, next_thread: Option<String>, cx: &mut Context<Self>) {
        self.thread_list.visit_thread_id = next_thread;
        self.thread_list.visit_seen = None;
        self.thread_list.visit_machine = ThreadVisits::new();
        let Some(thread_id) = self.thread_list.visit_thread_id.clone() else {
            return;
        };
        let Some(row) = self.view.catalog().thread(&thread_id).cloned() else {
            return;
        };
        let last_visit = visit_last_visit(cx, &row);
        let at = runtime_now(&*cx);
        let focused = self.thread_list.visit_focused;
        let marker = ThreadVisitMarker::from_row(&row);
        let (machine, visit) =
            ThreadVisits::new().opened(at, marker.change_time, last_visit, focused);
        self.thread_list.visit_machine = machine;
        self.thread_list.visit_seen = Some(marker);
        if let Some(visit) = visit {
            self.deliver_thread_visit(&thread_id, visit, cx);
        }
    }

    fn observe_visit_row(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.thread_list.visit_thread_id.clone() else {
            return;
        };
        let Some(row) = self.view.catalog().thread(&thread_id).cloned() else {
            return;
        };
        let marker = ThreadVisitMarker::from_row(&row);
        if self.thread_list.visit_seen.as_ref() == Some(&marker) {
            return;
        }
        let previous = self.thread_list.visit_seen.replace(marker.clone());
        let last_visit = visit_last_visit(cx, &row);
        let at = runtime_now(&*cx);
        let finish_time = marker.run.as_ref().and_then(|run| run.finish_time);
        let current = self.thread_list.visit_machine.clone();
        let (machine, visit) = if ThreadVisitMarker::run_ended(previous.as_ref(), &marker) {
            current.run_ended(at, marker.change_time, finish_time, last_visit)
        } else {
            current.record_changed(at, marker.change_time, last_visit)
        };
        self.thread_list.visit_machine = machine;
        if let Some(visit) = visit {
            self.deliver_thread_visit(&thread_id, visit, cx);
        }
    }

    fn open_row_last_visit(&self, cx: &App) -> Option<Timestamp> {
        let thread_id = self.thread_list.visit_thread_id.as_deref()?;
        let row = self.view.catalog().thread(thread_id)?;
        visit_last_visit(cx, row)
    }

    fn deliver_thread_visit(&mut self, thread_id: &str, visit: Timestamp, cx: &mut Context<Self>) {
        let visit_ms = visit_millis_ceil(visit);
        crate::app_lifecycle::record_thread_visit(cx, thread_id, visit_ms);
        let connected = self.state.connection.state == ConnectionState::Connected;
        if let Some(pending) = self
            .thread_list
            .visit_outbox
            .deliver(connected, thread_id, visit_ms)
        {
            self.start_visit_call(pending, cx);
        }
        self.thread_list.visits_revision = self.thread_list.visits_revision.wrapping_add(1);
        cx.notify();
    }

    pub(crate) fn sync_pending_thread_visits(&mut self, cx: &mut Context<Self>) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let pending = self.thread_list.visit_outbox.take_pending(connected);
        for visit in pending {
            self.start_visit_call(visit, cx);
        }
    }

    pub(crate) fn reconcile_thread_visits(&mut self, cx: &mut Context<Self>) {
        let rows = self.view.catalog().threads.clone();
        let cleared: Vec<String> = with_sidebar_visits(cx, |saved| {
            rows.iter()
                .filter_map(|row| {
                    let saved_ms = *saved.get(&row.thread_id)?;
                    saved_visit_covered(row, saved_ms).then(|| row.thread_id.clone())
                })
                .collect()
        })
        .unwrap_or_default();
        if cleared.is_empty() {
            return;
        }
        for thread_id in cleared {
            crate::app_lifecycle::clear_thread_visit(cx, &thread_id);
        }
        self.thread_list.visits_revision = self.thread_list.visits_revision.wrapping_add(1);
        cx.notify();
    }

    pub(crate) fn apply_visit_thread_result(
        &mut self,
        command_id: &str,
        result: Result<VisitThreadReply, ClientError>,
    ) {
        let error = result.as_ref().err().map(ClientError::tag);
        if let Some(failure) = self.thread_list.visit_outbox.finished(command_id, error) {
            log_visit_failure(&failure.thread_id, failure.error);
        }
    }

    fn start_visit_call(&mut self, visit: PendingVisit, cx: &mut Context<Self>) {
        let Some(visit_time) = visit_time_text(visit.visit_ms) else {
            log_visit_failure(&visit.thread_id, VISIT_ERROR_TIME);
            return;
        };
        let command_id = match new_command_id(random_id_source) {
            Ok(command_id) => command_id,
            Err(error) => {
                log_visit_failure(&visit.thread_id, error.tag());
                return;
            }
        };
        let input = VisitThreadInput {
            thread_id: visit.thread_id.clone(),
            visit_time,
        };
        if crate::app_lifecycle::start_thread_visit(cx, command_id.clone(), input) {
            self.thread_list.visit_outbox.started(command_id, visit);
        } else {
            log_visit_failure(&visit.thread_id, VISIT_ERROR_START);
        }
    }

    fn advance_visit_tick(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.thread_list.visit_thread_id.clone() else {
            return;
        };
        let last_visit = self.open_row_last_visit(cx);
        let at = runtime_now(&*cx);
        let current = self.thread_list.visit_machine.clone();
        let (machine, visit) = current.tick(at, last_visit);
        self.thread_list.visit_machine = machine;
        if let Some(visit) = visit {
            self.deliver_thread_visit(&thread_id, visit, cx);
        }
    }

    pub(crate) fn render_sidebar_content(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> SidebarContent {
        self.update_thread_list(cx);
        self.sync_thread_list_timer(cx);
        let header = self.render_sidebar_header(theme, cx);
        let list = self.render_sidebar_list(theme, cx);
        SidebarContent { header, list }
    }

    fn render_sidebar_header(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let chords = effective_new_thread_chords(self.environment.keyboard_bindings());
        let labels: Vec<String> = chords
            .iter()
            .map(|chord| shortcut_label(chord, Platform::current()))
            .collect();
        let tooltip =
            texts::sidebar_tooltip_text(texts::SIDEBAR_NEW_THREAD_LABEL, &labels.join(", "));
        let enabled = self.new_thread_enabled(cx);
        let focus = self.thread_list.new_thread_focus.clone();
        let tooltip_for_view = tooltip.clone();
        let mut button = div()
            .id(SIDEBAR_NEW_THREAD_ID)
            .debug_selector(|| SIDEBAR_NEW_THREAD_ID.to_string())
            .track_focus(&focus)
            .tab_stop(true)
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
            .tooltip(move |_window, cx| sidebar_tooltip_entity(tooltip_for_view.clone(), cx).into())
            .child(texts::SIDEBAR_NEW_THREAD_LABEL);
        if enabled {
            button = button.aria_description(tooltip).on_click(cx.listener(
                |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                    this.on_new_thread_action(&NewThread, window, cx);
                },
            ));
        } else {
            button = button
                .aria_description(format!("{tooltip}, {DISABLED_DESCRIPTION}"))
                .text_color(rgb(theme.palette.muted_foreground));
        }
        button.into_any_element()
    }

    fn new_thread_enabled(&self, cx: &Context<Self>) -> bool {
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
        let row_count = self.thread_list.rows.len();
        let content: AnyElement = if row_count == 0 {
            div()
                .id(EMPTY_NOTE_ID)
                .role(Role::Label)
                .aria_label(texts::SIDEBAR_LIST_PLACEHOLDER)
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
        div()
            .id(SIDEBAR_LIST_ID)
            .debug_selector(|| SIDEBAR_LIST_ID.to_string())
            .role(Role::List)
            .aria_label(texts::SIDEBAR_LIST_ARIA_LABEL)
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .child(content)
            .into_any_element()
    }

    fn render_thread_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = Arc::clone(&self.thread_list.rows);
        let mut items = Vec::with_capacity(range.len());
        for index in range {
            let Some(row) = rows.get(index).cloned() else {
                continue;
            };
            items.push(self.render_thread_row(&row, window, cx));
        }
        items
    }

    fn render_thread_row(
        &mut self,
        row: &ThreadListRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = crate::main_window::current_theme(cx);
        let handle = self.thread_row_focus(&row.thread_id, window, cx);
        let element = self.thread_row_element(row, &handle, &theme, cx);
        let element = attach_title(element, row);
        attach_status_slot(element, row, &theme).into_any_element()
    }

    fn thread_row_element(
        &mut self,
        row: &ThreadListRow,
        handle: &FocusHandle,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row_id = thread_row_id(&row.thread_id);
        let debug_id = row_id.clone();
        let click_thread = row.thread_id.clone();
        let press_thread = row.thread_id.clone();
        let mut element = div()
            .id(row_id)
            .debug_selector(move || debug_id.clone())
            .track_focus(handle)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(row.screen_reader_name.clone())
            .aria_selected(row.mark.open)
            .flex()
            .items_center()
            .gap(px(SIDEBAR_ROW_GAP))
            .h(px(SIDEBAR_ROW_HEIGHT))
            .w_full()
            .px(px(SIDEBAR_ROW_PADDING_X))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                    this.thread_list.row_focus_from_pointer = Some(press_thread.clone());
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_sidebar_thread(click_thread.clone(), window, cx);
            }));
        if row.mark.open {
            element = element
                .bg(rgb(theme.palette.selection_background))
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .bottom(px(0.0))
                        .w(px(SIDEBAR_OPEN_BAR_WIDTH))
                        .bg(rgb(theme.palette.accent)),
                );
        }
        element
    }

    fn thread_row_focus(
        &mut self,
        thread_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        if let Some(handle) = self.thread_list.focus_handles.get(thread_id) {
            return handle.clone();
        }
        let handle = cx.focus_handle().tab_stop(true);
        let enter_id = thread_id.to_string();
        let focus_in = cx.on_focus_in(&handle, window, move |this, window, cx| {
            if window.last_input_was_keyboard() {
                this.thread_list.row_focus_from_pointer = None;
            } else {
                this.thread_list.row_focus_from_pointer = Some(enter_id.clone());
            }
            cx.notify();
        });
        let leave_id = thread_id.to_string();
        let blur = cx.on_blur(&handle, window, move |this, _window, cx| {
            if this.thread_list.row_focus_from_pointer.as_deref() == Some(leave_id.as_str()) {
                this.thread_list.row_focus_from_pointer = None;
                cx.notify();
            }
        });
        self.thread_list
            .focus_handles
            .insert(thread_id.to_string(), handle.clone());
        self.thread_list.row_focus_subscriptions.insert(
            thread_id.to_string(),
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
        let result = with_sidebar_visits(cx, |saved_visits| {
            build_thread_list(ThreadListInput {
                rows,
                connection,
                open_thread,
                saved_visits,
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
                    now,
                })
            }
        }
    }

    fn update_thread_list(&mut self, cx: &mut Context<Self>) -> ThreadListTick {
        let rows = self.view.catalog().threads.clone();
        let connection = self.state.connection.state;
        let open_thread = self.view.route().thread_id();
        let key = ThreadListKey {
            rows: Arc::clone(&rows),
            connection,
            open_thread: open_thread.map(str::to_string),
            visits_revision: self.thread_list.visits_revision,
            tick_revision: self.thread_list.tick_revision,
        };
        if self.thread_list.list_key.as_ref() == Some(&key) {
            return self.thread_list.tick;
        }
        let list = self.build_list_for(cx, &rows, connection, open_thread, Timestamp::now());
        let anchor = self.thread_list_scroll_anchor();
        let ids: BTreeSet<String> = list.rows.iter().map(|row| row.thread_id.clone()).collect();
        self.thread_list
            .focus_handles
            .retain(|id, _| ids.contains(id));
        self.thread_list
            .row_focus_subscriptions
            .retain(|id, _| ids.contains(id));
        let ThreadList {
            rows: model_rows,
            tick,
        } = list;
        self.thread_list.rows = Arc::new(model_rows);
        self.thread_list.tick = tick;
        self.thread_list.list_key = Some(key);
        self.restore_thread_list_scroll(anchor);
        tick
    }

    fn thread_list_scroll_anchor(&self) -> Option<(String, f32, f32)> {
        let offset = self
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .offset();
        let scroll_top = -offset.y.as_f32();
        if scroll_top <= 0.0 {
            return None;
        }
        let index = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        let within = scroll_top - index as f32 * SIDEBAR_ROW_HEIGHT;
        self.thread_list
            .rows
            .get(index)
            .map(|row| (row.thread_id.clone(), within, offset.x.as_f32()))
    }

    fn restore_thread_list_scroll(&self, anchor: Option<(String, f32, f32)>) {
        let Some((thread_id, within, x)) = anchor else {
            return;
        };
        let Some(index) = self
            .thread_list
            .rows
            .iter()
            .position(|row| row.thread_id == thread_id)
        else {
            return;
        };
        let scroll_top = index as f32 * SIDEBAR_ROW_HEIGHT + within;
        let base = self
            .thread_list
            .scroll_handle
            .0
            .borrow()
            .base_handle
            .clone();
        base.set_offset(point(px(x), px(-scroll_top)));
    }

    fn desired_timer(&self) -> ThreadListTimer {
        let list = list_timer_kind(self.thread_list.tick);
        let visit_due = if self.thread_list.visit_thread_id.is_some() {
            self.thread_list.visit_machine.pending_deadline()
        } else {
            None
        };
        ThreadListTimer { list, visit_due }
    }

    fn sync_thread_list_timer(&mut self, cx: &mut Context<Self>) {
        let desired = self.desired_timer();
        if desired.is_none() {
            self.thread_list.timer = None;
            self.thread_list.timer_kind = ThreadListTimer::NONE;
            self.thread_list.timer_generation = self.thread_list.timer_generation.wrapping_add(1);
            return;
        }
        if desired == self.thread_list.timer_kind && self.thread_list.timer.is_some() {
            return;
        }
        self.start_thread_list_timer(desired, cx);
    }

    fn start_thread_list_timer(&mut self, kind: ThreadListTimer, cx: &mut Context<Self>) {
        self.thread_list.timer_kind = kind;
        self.thread_list.timer_generation = self.thread_list.timer_generation.wrapping_add(1);
        let generation = self.thread_list.timer_generation;
        let mut delay = timer_delay(kind, runtime_now(&*cx));
        self.thread_list.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                let next = this.update(cx, |view, cx| {
                    if view.thread_list.timer_generation != generation {
                        return None;
                    }
                    view.thread_list.tick_revision = view.thread_list.tick_revision.wrapping_add(1);
                    view.advance_visit_tick(cx);
                    view.update_thread_list(cx);
                    let next_kind = view.desired_timer();
                    view.thread_list.timer_kind = next_kind;
                    cx.notify();
                    if next_kind.is_none() {
                        None
                    } else {
                        Some(timer_delay(next_kind, runtime_now(&*cx)))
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

fn attach_title(element: Stateful<Div>, row: &ThreadListRow) -> Stateful<Div> {
    element.child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .child(row.title.clone()),
    )
}

fn visit_last_visit(cx: &App, row: &ThreadRow) -> Option<Timestamp> {
    with_sidebar_visits(cx, |saved| effective_last_visit(row, saved)).flatten()
}

fn log_visit_failure(thread_id: &str, error: &'static str) {
    crate::app_log_writer::log_event(
        VISIT_FAILED_LOG_EVENT,
        &[("thread_id", thread_id), ("error", error)],
    );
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

fn timer_delay(kind: ThreadListTimer, now: Duration) -> Duration {
    let list = match kind.list {
        ListTimer::None => None,
        ListTimer::EverySecond => Some(EVERY_SECOND),
        ListTimer::Minute { due_ms } => {
            let now_ms = Timestamp::now().as_millisecond();
            let delay_ms = due_ms.saturating_sub(now_ms).max(0);
            Some(Duration::from_millis(u64::try_from(delay_ms).unwrap_or(0)))
        }
    };
    let visit = kind.visit_due.map(|due| due.saturating_sub(now));
    match (list, visit) {
        (Some(list), Some(visit)) => list.min(visit),
        (Some(list), None) => list,
        (None, Some(visit)) => visit,
        (None, None) => Duration::ZERO,
    }
}
