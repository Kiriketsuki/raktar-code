//! GPUI view of the sidebar thread list for spec 09 B1 to B18 and E13 to E15.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Role, Stateful, StatefulInteractiveElement, Styled, Task,
    UniformListScrollHandle, Window, div, px, rgb, uniform_list,
};
use jiff::Timestamp;

use crate::app_lifecycle::{fatal_shown, local_state, runtime_now, with_drafts};
use crate::main_window::MainWindow;
use crate::new_thread::{NewThread, new_thread_allowed, new_thread_project_id};
use crate::route_view::Route;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::shortcuts::{Platform, effective_new_thread_chords, shortcut_label};
use crate::sidebar_view::{SIDEBAR_LIST_ID, SidebarContent, sidebar_tooltip_entity};
use crate::texts;
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, SIDEBAR_PART_PADDING_X, SIDEBAR_PART_PADDING_Y,
    SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_PADDING_X, SIDEBAR_STATUS_FONT_SIZE,
    TEXT_SIZE_BODY, Theme,
};
use crate::thread_list_model::{
    EVERY_SECOND, ThreadList, ThreadListInput, ThreadListRow, ThreadListTick, active_project_id,
    build_thread_list, effective_last_visit,
};
use crate::thread_visits::{ThreadVisitMarker, ThreadVisits};

pub const SIDEBAR_NEW_THREAD_ID: &str = "sidebar-new-thread";
const THREAD_ROWS_LIST_ID: &str = "thread-list-rows";
const EMPTY_NOTE_ID: &str = "sidebar-empty-note";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThreadListTimer {
    None,
    EverySecond,
    Minute { due_ms: i64 },
}

pub(crate) struct ThreadListView {
    rows: Arc<Vec<ThreadListRow>>,
    tick: ThreadListTick,
    focus_handles: BTreeMap<String, FocusHandle>,
    new_thread_focus: FocusHandle,
    scroll_handle: UniformListScrollHandle,
    timer: Option<Task<()>>,
    timer_kind: ThreadListTimer,
    timer_generation: u64,
    visit_thread_id: Option<String>,
    visit_machine: ThreadVisits,
    visit_seen: Option<ThreadVisitMarker>,
    visit_focused: bool,
}

impl ThreadListView {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            rows: Arc::new(Vec::new()),
            tick: ThreadListTick::None,
            focus_handles: BTreeMap::new(),
            new_thread_focus: cx.focus_handle().tab_stop(true),
            scroll_handle: UniformListScrollHandle::new(),
            timer: None,
            timer_kind: ThreadListTimer::None,
            timer_generation: 0,
            visit_thread_id: None,
            visit_machine: ThreadVisits::new(),
            visit_seen: None,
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

    pub fn new_thread_button_focus(&self) -> &FocusHandle {
        &self.thread_list.new_thread_focus
    }

    pub(crate) fn sync_thread_visit_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.is_window_active();
        self.apply_visit_focus(focused, cx);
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
        let saved = saved_visits(cx);
        let last_visit = effective_last_visit(&row, &saved);
        let at = runtime_now(&*cx);
        let focused = self.thread_list.visit_focused;
        let (machine, visit) = ThreadVisits::new().opened(at, row.updated_at, last_visit, focused);
        self.thread_list.visit_machine = machine;
        self.thread_list.visit_seen = Some(ThreadVisitMarker::from_row(&row));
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
        let saved = saved_visits(cx);
        let last_visit = effective_last_visit(&row, &saved);
        let at = runtime_now(&*cx);
        let finish_time = marker.run.as_ref().and_then(|run| run.finish_time);
        let current = self.thread_list.visit_machine.clone();
        let (machine, visit) = if ThreadVisitMarker::run_ended(previous.as_ref(), &marker) {
            current.run_ended(at, marker.updated_at, finish_time, last_visit)
        } else {
            current.record_changed(at, marker.updated_at, last_visit)
        };
        self.thread_list.visit_machine = machine;
        if let Some(visit) = visit {
            self.deliver_thread_visit(&thread_id, visit, cx);
        }
    }

    fn open_row_last_visit(&self, cx: &App) -> Option<Timestamp> {
        let thread_id = self.thread_list.visit_thread_id.as_deref()?;
        let row = self.view.catalog().thread(thread_id)?;
        let saved = saved_visits(cx);
        effective_last_visit(row, &saved)
    }

    fn deliver_thread_visit(&mut self, thread_id: &str, visit: Timestamp, cx: &mut Context<Self>) {
        // Issue #367 sends the typed Visit thread command here before the saved time.
        crate::app_lifecycle::record_thread_visit(cx, thread_id, visit.as_millisecond());
        cx.notify();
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = crate::main_window::current_theme(cx);
        let handle = self.thread_row_focus(&row.thread_id, cx);
        let element = self.thread_row_element(row, &handle, &theme, cx);
        let element = attach_title_and_open(element, row, &theme);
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
        let key_thread = row.thread_id.clone();
        let mut element = div()
            .id(row_id)
            .debug_selector(move || debug_id.clone())
            .track_focus(handle)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(row.screen_reader_name.clone())
            .flex()
            .items_center()
            .gap(px(SIDEBAR_ROW_GAP))
            .h(px(SIDEBAR_ROW_HEIGHT))
            .w_full()
            .px(px(SIDEBAR_ROW_PADDING_X))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_sidebar_thread(click_thread.clone(), window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if is_row_activate_key(event) {
                    this.open_sidebar_thread(key_thread.clone(), window, cx);
                }
            }));
        if row.mark.open {
            element = element.bg(rgb(theme.palette.selection_background));
        }
        element
    }

    fn thread_row_focus(&mut self, thread_id: &str, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = self.thread_list.focus_handles.get(thread_id) {
            return handle.clone();
        }
        let handle = cx.focus_handle().tab_stop(true);
        self.thread_list
            .focus_handles
            .insert(thread_id.to_string(), handle.clone());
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

    fn compute_thread_list(&self, cx: &mut Context<Self>) -> ThreadList {
        let saved_visits = saved_visits(cx);
        let catalog = self.view.catalog();
        let project_id = active_project_id(catalog).map(str::to_string);
        let open_thread = self.view.route().thread_id().map(str::to_string);
        build_thread_list(ThreadListInput {
            rows: &catalog.threads,
            project_id: project_id.as_deref(),
            connection: self.state.connection.state,
            open_thread: open_thread.as_deref(),
            saved_visits: &saved_visits,
            now: Timestamp::now(),
        })
    }

    fn update_thread_list(&mut self, cx: &mut Context<Self>) -> ThreadListTick {
        let list = self.compute_thread_list(cx);
        let ids: BTreeSet<String> = list.rows.iter().map(|row| row.thread_id.clone()).collect();
        self.thread_list
            .focus_handles
            .retain(|id, _| ids.contains(id));
        self.thread_list.rows = Arc::new(list.rows);
        self.thread_list.tick = list.tick;
        list.tick
    }

    fn sync_thread_list_timer(&mut self, cx: &mut Context<Self>) {
        let desired = timer_kind(self.thread_list.tick);
        if desired == ThreadListTimer::None {
            self.thread_list.timer = None;
            self.thread_list.timer_kind = ThreadListTimer::None;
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
        let mut delay = timer_delay(kind);
        self.thread_list.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                let next = this.update(cx, |view, cx| {
                    if view.thread_list.timer_generation != generation {
                        return None;
                    }
                    let tick = view.update_thread_list(cx);
                    let next_kind = timer_kind(tick);
                    view.thread_list.timer_kind = next_kind;
                    cx.notify();
                    if next_kind == ThreadListTimer::None {
                        None
                    } else {
                        Some(timer_delay(next_kind))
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

fn attach_title_and_open(
    mut element: Stateful<Div>,
    row: &ThreadListRow,
    theme: &Theme,
) -> Stateful<Div> {
    element = element.child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .child(row.title.clone()),
    );
    if row.mark.open {
        element = element.child(
            div()
                .flex_none()
                .text_size(px(SIDEBAR_STATUS_FONT_SIZE))
                .text_color(rgb(theme.palette.accent))
                .child(texts::THREAD_ROW_OPEN_MARK),
        );
    }
    element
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

fn is_row_activate_key(event: &KeyDownEvent) -> bool {
    if event.keystroke.modifiers.modified() {
        return false;
    }
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

fn timer_kind(tick: ThreadListTick) -> ThreadListTimer {
    match tick {
        ThreadListTick::None => ThreadListTimer::None,
        ThreadListTick::EverySecond => ThreadListTimer::EverySecond,
        ThreadListTick::Minute { due_ms } => ThreadListTimer::Minute { due_ms },
    }
}

fn timer_delay(kind: ThreadListTimer) -> Duration {
    match kind {
        ThreadListTimer::None => Duration::ZERO,
        ThreadListTimer::EverySecond => EVERY_SECOND,
        ThreadListTimer::Minute { due_ms } => {
            let now_ms = Timestamp::now().as_millisecond();
            let delay_ms = due_ms.saturating_sub(now_ms).max(0);
            Duration::from_millis(u64::try_from(delay_ms).unwrap_or(0))
        }
    }
}

fn saved_visits(cx: &App) -> BTreeMap<String, i64> {
    local_state(cx)
        .map(|state| state.sidebar.last_visit_times)
        .unwrap_or_default()
}
