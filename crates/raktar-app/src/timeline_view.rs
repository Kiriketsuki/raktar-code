//! GPUI view state and scrolling of the conversation timeline of spec 11.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, IntoElement, ListAlignment,
    ListOffset, ListState, ParentElement, Render, Styled, Subscription, Window, div, list, px,
};
use raktar_client::ThreadNote;

use crate::local_time::{ClockStyle, PresentTime};
use crate::main_window::current_theme;
use crate::message_text_view::{MessageTextBlockView, MessageTextView};
use crate::preferences::DevicePreferences;
use crate::route_view::ThreadData;
use crate::system_clock::SystemClockFormat;
use crate::texts;
use crate::theme::{
    CONTENT_GAP, TEXT_SIZE_BODY, TIMELINE_END_BAND, TIMELINE_ROW_HEIGHT_HINT,
    TIMELINE_SCROLL_INSET, Theme,
};
use crate::timeline_follow::KeptPlace;
use crate::timeline_layout::column_layout;
use crate::timeline_model::{COPY_FEEDBACK, ClipboardPort, TimelineModel};
use crate::timeline_row_view::{
    RenderContext, TimelineEntry, copy_notice_line, note_line, notice_close_button, render_row,
    scroll_to_end_button,
};
use crate::timeline_rows::{
    EarlyMessage, TimelineRow, TimelineRow::Assistant, TimelineRow::Tool, TimelineRow::User,
};

pub(crate) type FocusMap = Rc<RefCell<HashMap<String, FocusHandle>>>;

struct TextSource {
    source: Entity<MessageTextView>,
    text: String,
    block_count: usize,
    blocks: Vec<Entity<MessageTextBlockView>>,
    _subscription: Subscription,
}

pub struct TimelineView {
    model: TimelineModel,
    list: ListState,
    rows: Rc<Vec<TimelineRow>>,
    entries: Rc<Vec<TimelineEntry>>,
    expanded: Rc<BTreeSet<String>>,
    entry_count: usize,
    text_sources: HashMap<String, TextSource>,
    text_blocks: Rc<HashMap<String, Vec<Entity<MessageTextBlockView>>>>,
    pending_place: Option<KeptPlace>,
    focus: FocusMap,
    hovered: Option<String>,
    note: Option<ThreadNote>,
    started: Instant,
    last_column_width: f32,
    area_width: f32,
}

impl TimelineView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let started = cx.background_executor().now();
        let list = ListState::new(0, ListAlignment::Top, px(TIMELINE_END_BAND))
            .with_uniform_item_height(px(TIMELINE_ROW_HEIGHT_HINT));
        let weak = cx.weak_entity();
        let state = list.clone();
        list.set_scroll_handler(move |_event, window, cx| {
            let state = state.clone();
            let weak = weak.clone();
            window.defer(cx, move |_window, cx| {
                let _ = weak.update(cx, |view, cx| view.on_list_scrolled(&state, cx));
            });
        });
        Self {
            model: TimelineModel::new(),
            list,
            rows: Rc::new(Vec::new()),
            entries: Rc::new(Vec::new()),
            expanded: Rc::new(BTreeSet::new()),
            entry_count: 0,
            text_sources: HashMap::new(),
            text_blocks: Rc::new(HashMap::new()),
            pending_place: None,
            focus: Rc::new(RefCell::new(HashMap::new())),
            hovered: None,
            note: None,
            started,
            last_column_width: 0.0,
            area_width: 0.0,
        }
    }

    pub(crate) fn set_area_width(&mut self, area_width: f32) {
        self.area_width = area_width.max(0.0);
    }

    pub(crate) fn set_thread_route(&mut self, thread_id: Option<String>, cx: &mut Context<Self>) {
        let current = self.model.thread_id().map(str::to_string);
        if current == thread_id {
            return;
        }
        if current.is_some() {
            self.save_place();
        }
        let saved = self.model.open_thread(thread_id);
        self.pending_place = saved;
        self.rows = Rc::new(Vec::new());
        self.entries = Rc::new(Vec::new());
        self.expanded = Rc::new(BTreeSet::new());
        self.entry_count = 0;
        self.text_sources.clear();
        self.text_blocks = Rc::new(HashMap::new());
        self.hovered = None;
        self.note = None;
        self.list.reset(0);
        cx.notify();
    }

    pub(crate) fn apply_thread_data(&mut self, data: Option<ThreadData>, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        let next_note = data.as_ref().and_then(|value| value.note);
        let note_changed = self.note != next_note;
        self.note = next_note;
        let rows_changed = self.model.apply_thread_data(data.as_ref());
        if rows_changed {
            self.sync_entries(cx);
        }
        if rows_changed || note_changed {
            cx.notify();
        }
    }

    pub(crate) fn refresh_clock(&mut self, cx: &mut Context<Self>) {
        self.sync_clock(cx);
        cx.notify();
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>, cx: &mut Context<Self>) {
        if self.model.set_early(early) {
            self.sync_entries(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_hovered(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(id.to_string())
        } else if self.hovered.as_deref() == Some(id) {
            None
        } else {
            self.hovered.clone()
        };
        if next != self.hovered {
            self.hovered = next;
            cx.notify();
        }
    }

    pub(crate) fn toggle_fold(&mut self, item_id: &str, cx: &mut Context<Self>) {
        self.model.toggle_expanded(item_id);
        self.expanded = Rc::new(self.model.expanded_rows().clone());
        if self.entry_count > 0 {
            self.list.remeasure_items(0..self.entry_count);
        }
        if self.model.follow().is_following() {
            self.list.scroll_to_end();
        }
        cx.notify();
    }

    pub(crate) fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        self.model.jump_to_end();
        self.list.scroll_to_end();
        cx.notify();
    }

    pub(crate) fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.model.dismiss_notice();
        cx.notify();
    }

    pub(crate) fn copy_item(&mut self, item_id: &str, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let success = {
            let app: &App = cx;
            let mut clipboard = GpuiClipboard { app };
            self.model.copy_row(item_id, &mut clipboard, now)
        };
        if success {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(COPY_FEEDBACK).await;
                let updated = this.update(cx, |view, cx| {
                    let now = view.now(cx);
                    view.model.expire_copied(now);
                    cx.notify();
                });
                if updated.is_err() {
                    // The timeline view is gone, so the timer stops.
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn on_list_scrolled(&mut self, list: &ListState, cx: &mut Context<Self>) {
        let distance = distance_from_end(list, self.entry_count);
        self.model.person_scrolled(distance);
        cx.notify();
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        self.model.set_clock_style(clock_style(cx));
        if let Some(now) = PresentTime::now() {
            self.model.set_present(now);
        }
    }

    fn now(&self, cx: &Context<Self>) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.started)
    }

    fn save_place(&mut self) {
        let (first_row, block_index, offset) = if self.entries.is_empty() {
            (String::new(), None, 0)
        } else {
            let top = self.list.logical_scroll_top();
            let index = top.item_ix.min(self.entries.len().saturating_sub(1));
            let entry = self.entries.get(index);
            let id = entry
                .and_then(|entry| self.rows.get(entry.row_index))
                .map(row_id)
                .unwrap_or_default();
            let block_index = entry.and_then(|entry| entry.block_index);
            let offset = if top.item_ix >= self.entries.len() {
                0
            } else {
                top.offset_in_item.as_f32().round() as i32
            };
            (id, block_index, offset)
        };
        self.model.leave_thread(&first_row, block_index, offset);
    }

    fn sync_entries(&mut self, cx: &mut Context<Self>) {
        let previous_top = self.list.logical_scroll_top();
        let previous_entry = self.entry_identity(previous_top.item_ix, previous_top.offset_in_item);
        let next_rows = Rc::new(self.model.rows().to_vec());
        self.sync_text_sources(&next_rows, cx);
        let next_entries = Rc::new(build_entries(&next_rows, &self.text_sources));
        let next_expanded = Rc::new(self.model.expanded_rows().clone());
        let old = self.entry_count;
        let new = next_entries.len();
        match (old, new) {
            (_, 0) => self.list.reset(0),
            (old, new) if old != new => {
                self.list
                    .reset_with_uniform_height(new, px(TIMELINE_ROW_HEIGHT_HINT));
            }
            (_, new) => self.list.remeasure_items(0..new),
        }
        self.rows = next_rows;
        self.entries = next_entries;
        self.expanded = next_expanded;
        self.entry_count = new;
        if self.model.follow().is_following() {
            self.pending_place = None;
            if new > 0 {
                self.list.scroll_to_end();
            }
        } else if let Some(place) = self.pending_place.clone() {
            if self.try_restore_place(&place) {
                self.pending_place = None;
            }
        } else if let Some((row, block, offset)) = previous_entry
            && let Some(index) = self.entry_position(&row, block)
        {
            self.list.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: offset,
            });
        }
    }

    fn sync_text_sources(&mut self, rows: &[TimelineRow], cx: &mut Context<Self>) {
        let mut keep = BTreeSet::new();
        for row in rows {
            let Some((id, text, preserve)) = text_message(row) else {
                continue;
            };
            keep.insert(id.to_string());
            if let Some(state) = self.text_sources.get_mut(id) {
                if state.text != text {
                    let next = text.to_string();
                    state
                        .source
                        .update(cx, |view, cx| view.set_text(next.clone(), cx));
                    state.text = next;
                }
            } else {
                let source = cx.new(|cx| MessageTextView::new(text.to_string(), preserve, cx));
                let subscription = cx.observe(&source, |view: &mut TimelineView, _source, cx| {
                    view.on_text_source_changed(cx)
                });
                self.text_sources.insert(
                    id.to_string(),
                    TextSource {
                        source,
                        text: text.to_string(),
                        block_count: 0,
                        blocks: Vec::new(),
                        _subscription: subscription,
                    },
                );
            }
        }
        self.text_sources.retain(|id, _| keep.contains(id));
        self.refresh_text_blocks(cx);
    }

    fn refresh_text_blocks(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.text_sources.keys().cloned().collect();
        for id in ids {
            let (source, existing) = {
                let Some(state) = self.text_sources.get(&id) else {
                    continue;
                };
                (state.source.clone(), state.blocks.clone())
            };
            let app: &App = cx;
            let count = source.read_with(app, |view, _| view.top_level_block_count());
            let blocks = build_blocks(&source, &existing, count, cx);
            if let Some(state) = self.text_sources.get_mut(&id) {
                state.block_count = count;
                state.blocks = blocks;
            }
        }
        let blocks = self
            .text_sources
            .iter()
            .map(|(id, state)| (id.clone(), state.blocks.clone()))
            .collect();
        self.text_blocks = Rc::new(blocks);
    }

    pub(crate) fn on_text_source_changed(&mut self, cx: &mut Context<Self>) {
        self.sync_entries(cx);
        cx.notify();
    }

    fn entry_identity(
        &self,
        index: usize,
        offset: gpui::Pixels,
    ) -> Option<(String, Option<usize>, gpui::Pixels)> {
        if self.entries.is_empty() {
            return None;
        }
        let entry_index = index.min(self.entries.len().saturating_sub(1));
        let entry = self.entries.get(entry_index)?;
        let row = self.rows.get(entry.row_index)?;
        Some((row_id(row), entry.block_index, offset))
    }

    fn entry_position(&self, row: &str, block: Option<usize>) -> Option<usize> {
        if let Some(index) = self.entry_position_exact(row, block) {
            return Some(index);
        }
        self.entries.iter().position(|entry| {
            self.rows
                .get(entry.row_index)
                .is_some_and(|value| row_id(value) == row)
        })
    }

    fn entry_position_exact(&self, row: &str, block: Option<usize>) -> Option<usize> {
        self.entries.iter().position(|entry| {
            self.rows
                .get(entry.row_index)
                .is_some_and(|value| row_id(value) == row && entry.block_index == block)
        })
    }

    fn try_restore_place(&mut self, place: &KeptPlace) -> bool {
        if place.first_row.is_empty() {
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
            return true;
        }
        if let Some(index) = self.entry_position_exact(&place.first_row, place.block_index) {
            self.list.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: px(place.offset.max(0) as f32),
            });
            return true;
        }
        let row_exists = self.rows.iter().any(|row| row_id(row) == place.first_row);
        if row_exists || self.entry_count == 0 {
            return false;
        }
        if place.at_end {
            self.list.scroll_to_end();
        }
        true
    }

    fn ensure_entry_focus(
        &self,
        focus: &Rc<RefCell<HashMap<String, FocusHandle>>>,
        cx: &mut Context<Self>,
    ) {
        for row in self.rows.iter() {
            let id = row_id(row);
            let _ = ensure_focus(focus, cx, &format!("row:{id}"));
            match row {
                User(message) => {
                    let _ = ensure_focus(focus, cx, &format!("fold:{id}"));
                    if message.copy_source.is_some() {
                        let _ = ensure_focus(focus, cx, &format!("copy:{id}"));
                    }
                }
                Assistant(message) => {
                    if message.copy_source.is_some() {
                        let _ = ensure_focus(focus, cx, &format!("copy:{id}"));
                    }
                }
                Tool(_) => {}
            }
        }
    }
}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        self.sync_clock(cx);
        let column_width = self.sync_column_width(window);
        let focus = self.focus.clone();
        self.ensure_entry_focus(&focus, cx);
        let notice = self.model.notice().map(|item| item.reason.clone());
        let show_scroll = self.model.follow().shows_scroll_to_end();
        self.ensure_controls(&focus, cx, notice.is_some(), show_scroll);
        let weak = cx.weak_entity();
        let context = self.render_context(&theme, column_width, &focus, &weak, cx);
        let list_el = self.list_element(context);
        let root = div().relative().flex().flex_col().size_full();
        let root = self.add_notice(root, &theme, notice, &focus, &weak);
        let root = self.add_body(root, &theme, list_el);
        let root = self.add_note(root, &theme);
        self.add_scroll_control(root, &theme, show_scroll, &focus, &weak)
    }
}

impl TimelineView {
    fn sync_column_width(&mut self, window: &Window) -> f32 {
        let window_width = window.viewport_size().width.as_f32();
        let area_width = if self.area_width > 0.0 {
            self.area_width
        } else {
            window_width
        };
        let column = column_layout(window_width, area_width);
        if (column.width - self.last_column_width).abs() > f32::EPSILON {
            self.last_column_width = column.width;
            if self.entry_count > 0 {
                self.list.remeasure_items(0..self.entry_count);
            }
        }
        column.width
    }

    fn ensure_controls(
        &self,
        focus: &FocusMap,
        cx: &mut Context<Self>,
        notice: bool,
        show_scroll: bool,
    ) {
        if show_scroll {
            let _ = ensure_focus(focus, cx, "scroll-end");
        }
        if notice {
            let _ = ensure_focus(focus, cx, "notice-close");
        }
    }

    fn render_context(
        &self,
        theme: &Theme,
        column_width: f32,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> RenderContext {
        let now = self.now(cx);
        RenderContext {
            theme: *theme,
            column_width,
            clock: Rc::new(self.model.clock_config()),
            expanded: self.expanded.clone(),
            focus: focus.clone(),
            hovered: self.hovered.clone(),
            copied: self.model.copied_item(now).map(str::to_string),
            text_blocks: self.text_blocks.clone(),
            weak: weak.clone(),
        }
    }

    fn list_element(&self, context: RenderContext) -> gpui::List {
        let rows = self.rows.clone();
        let entries = self.entries.clone();
        list(self.list.clone(), move |index, window, _cx| {
            render_row(index, &rows, &entries, &context, window)
        })
        .flex_1()
        .w_full()
    }

    fn add_notice(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        notice: Option<String>,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if let Some(reason) = notice {
            let close = focus_handle(focus, "notice-close")
                .map(|handle| notice_close_button(theme, &handle, weak))
                .unwrap_or_else(|| div().into_any_element());
            root = root.child(copy_notice_line(theme, &reason, close));
        }
        root
    }

    fn add_body(&self, mut root: gpui::Div, theme: &Theme, list_el: gpui::List) -> gpui::Div {
        if self.model.shows_empty_note() {
            root = root.child(centered_note(
                theme,
                "timeline-empty",
                texts::TIMELINE_EMPTY_NOTE,
            ));
        } else {
            root = root.child(list_el);
        }
        root
    }

    fn add_note(&self, mut root: gpui::Div, theme: &Theme) -> gpui::Div {
        if let Some(text) = self.note.map(note_text) {
            root = root.child(centered_row(note_line(theme, "timeline-note", text)));
        }
        root
    }

    fn add_scroll_control(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        show_scroll: bool,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if show_scroll && let Some(handle) = focus_handle(focus, "scroll-end") {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(TIMELINE_SCROLL_INSET))
                    .right(px(TIMELINE_SCROLL_INSET))
                    .child(scroll_to_end_button(theme, &handle, weak)),
            );
        }
        root
    }
}

struct GpuiClipboard<'a> {
    app: &'a App,
}

impl ClipboardPort for GpuiClipboard<'_> {
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.app
            .write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        match self.app.read_from_clipboard().and_then(|item| item.text()) {
            Some(copied) if copied == text => Ok(()),
            _ => Err(texts::TIMELINE_COPY_REFUSED_REASON.to_string()),
        }
    }
}

fn clock_style(cx: &App) -> ClockStyle {
    let preferences = cx
        .try_global::<DevicePreferences>()
        .copied()
        .unwrap_or_default();
    let system = cx
        .try_global::<SystemClockFormat>()
        .cloned()
        .unwrap_or_default();
    system.style(preferences.clock_format)
}

fn note_text(note: ThreadNote) -> &'static str {
    match note {
        ThreadNote::Loading => texts::TIMELINE_LOADING_NOTE,
        ThreadNote::Syncing => texts::TIMELINE_SYNCING_NOTE,
        ThreadNote::Failed => texts::TIMELINE_FAILED_NOTE,
    }
}

fn row_id(row: &TimelineRow) -> String {
    match row {
        User(message) | Assistant(message) => message.item_id.clone(),
        Tool(tool) => tool.item_id.clone(),
    }
}

fn text_message(row: &TimelineRow) -> Option<(&str, &str, bool)> {
    match row {
        User(message) if !message.text.is_empty() => {
            Some((message.item_id.as_str(), message.text.as_str(), true))
        }
        Assistant(message) if !message.empty_response && !message.text.is_empty() => {
            Some((message.item_id.as_str(), message.text.as_str(), false))
        }
        _ => None,
    }
}

fn build_entries(
    rows: &[TimelineRow],
    sources: &HashMap<String, TextSource>,
) -> Vec<TimelineEntry> {
    let mut entries = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        let count = match row {
            Assistant(message) if !message.empty_response => sources
                .get(&message.item_id)
                .map_or(0, |source| source.block_count),
            _ => 0,
        };
        if count == 0 {
            entries.push(TimelineEntry {
                row_index,
                block_index: None,
            });
        } else {
            for block_index in 0..count {
                entries.push(TimelineEntry {
                    row_index,
                    block_index: Some(block_index),
                });
            }
        }
    }
    entries
}

fn build_blocks(
    source: &Entity<MessageTextView>,
    existing: &[Entity<MessageTextBlockView>],
    count: usize,
    cx: &mut Context<TimelineView>,
) -> Vec<Entity<MessageTextBlockView>> {
    (0..count)
        .map(|index| {
            if let Some(block) = existing.get(index) {
                return block.clone();
            }
            let source = source.clone();
            cx.new(|cx| MessageTextBlockView::new(source, index, cx))
        })
        .collect()
}

fn distance_from_end(list: &ListState, count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let viewport = list.viewport_bounds();
    match list.bounds_for_item(count - 1) {
        Some(bounds) => (bounds.bottom().as_f32() - viewport.bottom().as_f32()).max(0.0),
        None => f32::INFINITY,
    }
}

fn ensure_focus(
    focus: &FocusMap,
    cx: &mut Context<TimelineView>,
    key: &str,
) -> Option<FocusHandle> {
    if let Some(handle) = focus.borrow().get(key) {
        return Some(handle.clone());
    }
    let handle = cx.focus_handle().tab_stop(true);
    focus.borrow_mut().insert(key.to_string(), handle.clone());
    Some(handle)
}

fn focus_handle(focus: &FocusMap, key: &str) -> Option<FocusHandle> {
    focus.borrow().get(key).cloned()
}

fn centered_note(theme: &Theme, selector: &'static str, text: &'static str) -> gpui::Div {
    centered_row(note_line(theme, selector, text))
}

fn centered_row(child: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .py(px(CONTENT_GAP))
        .text_size(px(TEXT_SIZE_BODY))
        .child(child)
}

#[cfg(test)]
#[path = "timeline_view_tests.rs"]
mod tests;
