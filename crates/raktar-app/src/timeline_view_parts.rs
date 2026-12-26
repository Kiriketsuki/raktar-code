//! Pure helpers and caches for the conversation timeline view.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Font, InteractiveElement,
    IntoElement, ListOffset, ListState, ParentElement, Styled, div, px,
};
use raktar_client::ThreadNote;

use crate::control_look::control_focus_handle;
use crate::local_time::ClockStyle;
use crate::message_text_view::{MessageTextBlockView, MessageTextView};
use crate::preferences::DevicePreferences;
use crate::system_clock::SystemClockFormat;
use crate::texts;
use crate::theme::{CONTENT_GAP, TEXT_SIZE_BODY, Theme};
use crate::timeline_follow::KeptPlace;
use crate::timeline_model::ClipboardPort;
use crate::timeline_row_view::TimelineEntry;
use crate::timeline_rows::{TimelineRow, TimelineRow::Assistant, TimelineRow::User};
use crate::timeline_view::TimelineView;
use crate::tool_rows::ToolDetail;
use crate::window_frame::window_system_for_app;
use crate::window_frame_rule::WindowSystem;

pub(crate) type FocusMap = Rc<RefCell<HashMap<String, FocusHandle>>>;
pub(crate) type TextBlocks = Rc<RefCell<HashMap<String, Vec<Entity<MessageTextBlockView>>>>>;
pub(crate) type TextHeights = Rc<RefCell<TextHeightCache>>;

pub(crate) fn row_entries(
    row_index: usize,
    row: &TimelineRow,
    block_count: usize,
) -> Vec<TimelineEntry> {
    if let Assistant(message) = row
        && !message.empty_response
        && block_count > 0
    {
        return (0..block_count)
            .map(|block_index| TimelineEntry {
                row_index,
                block_index: Some(block_index),
            })
            .collect();
    }
    vec![TimelineEntry {
        row_index,
        block_index: None,
    }]
}

pub(crate) fn build_entries_and_ranges(
    rows: &[TimelineRow],
    block_counts: &HashMap<String, usize>,
) -> (Vec<TimelineEntry>, Vec<Range<usize>>) {
    let mut entries = Vec::new();
    let mut ranges = Vec::with_capacity(rows.len());
    for (row_index, row) in rows.iter().enumerate() {
        let start = entries.len();
        let count = match row {
            Assistant(message) => block_counts.get(&message.item_id).copied().unwrap_or(0),
            _ => 0,
        };
        entries.extend(row_entries(row_index, row, count));
        ranges.push(start..entries.len());
    }
    (entries, ranges)
}

pub(crate) fn build_blocks(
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

#[derive(Default)]
pub(crate) struct TextHeightCache {
    entries: HashMap<String, HeightEntry>,
}

// The content that a height belongs to. A new pointer is a new content.
enum HeightSource {
    Text(Arc<str>),
    Detail(ToolDetail),
}

impl HeightSource {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(own), Self::Text(new)) => Arc::ptr_eq(own, new),
            (Self::Detail(own), Self::Detail(new)) => Arc::ptr_eq(own, new),
            _ => false,
        }
    }
}

struct HeightEntry {
    source: HeightSource,
    width_bits: u32,
    font: Font,
    scale_bits: u32,
    height: f32,
}

impl TextHeightCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: &HashSet<String>) {
        self.entries.retain(|id, _| keep.contains(id));
    }

    pub(crate) fn height(
        &mut self,
        item_id: &str,
        text: &Arc<str>,
        width: f32,
        font: &Font,
        scale_factor: f32,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        let source = HeightSource::Text(text.clone());
        self.keyed(item_id, source, width, font, scale_factor, measure)
    }

    pub(crate) fn detail_height(
        &mut self,
        item_id: &str,
        detail: &ToolDetail,
        width: f32,
        font: &Font,
        scale_factor: f32,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        let source = HeightSource::Detail(detail.clone());
        self.keyed(item_id, source, width, font, scale_factor, measure)
    }

    fn keyed(
        &mut self,
        item_id: &str,
        source: HeightSource,
        width: f32,
        font: &Font,
        scale_factor: f32,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        let width_bits = width.to_bits();
        let scale_bits = scale_factor.to_bits();
        if let Some(entry) = self.entries.get(item_id)
            && entry.width_bits == width_bits
            && entry.scale_bits == scale_bits
            && entry.font == *font
            && entry.source.is(&source)
        {
            return entry.height;
        }
        let height = measure();
        self.entries.insert(
            item_id.to_string(),
            HeightEntry {
                source,
                width_bits,
                font: font.clone(),
                scale_bits,
                height,
            },
        );
        height
    }
}

pub(crate) fn ensure_focus_in(focus: &FocusMap, key: &str, cx: &mut App) -> FocusHandle {
    if let Some(handle) = focus.borrow().get(key) {
        return handle.clone();
    }
    let handle = control_focus_handle(cx);
    focus.borrow_mut().insert(key.to_string(), handle.clone());
    handle
}

pub(crate) fn focus_handle(focus: &FocusMap, key: &str) -> Option<FocusHandle> {
    focus.borrow().get(key).cloned()
}

pub(crate) fn prune_focus(focus: &FocusMap, rows: &HashMap<String, usize>) {
    let mut map = focus.borrow_mut();
    map.retain(|key, _| match key.split_once(':') {
        Some((_, id)) => rows.contains_key(id),
        None => true,
    });
}

pub(crate) fn row_id(row: &TimelineRow) -> String {
    row.item_id().to_string()
}

pub(crate) fn text_message(row: &TimelineRow) -> Option<(&str, Arc<str>, bool)> {
    match row {
        User(message) if !message.text.is_empty() => {
            Some((message.item_id.as_str(), message.text.clone(), true))
        }
        Assistant(message) if !message.empty_response && !message.text.is_empty() => {
            Some((message.item_id.as_str(), message.text.clone(), false))
        }
        _ => None,
    }
}

pub(crate) fn distance_from_end(list: &ListState, count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let viewport = list.viewport_bounds();
    match list.bounds_for_item(count - 1) {
        Some(bounds) => (bounds.bottom().as_f32() - viewport.bottom().as_f32()).max(0.0),
        None => f32::INFINITY,
    }
}

pub(crate) fn distance_from_top(list: &ListState, count: usize) -> f32 {
    if count == 0 {
        return f32::INFINITY;
    }
    let viewport = list.viewport_bounds();
    if let Some(bounds) = list.bounds_for_item(0) {
        return (viewport.top().as_f32() - bounds.top().as_f32()).max(0.0);
    }
    let top = list.logical_scroll_top();
    if top.item_ix == 0 {
        return top.offset_in_item.as_f32().max(0.0);
    }
    if top.item_ix == 1 {
        let in_item = top.offset_in_item.as_f32().max(0.0);
        let offset = (-list.scroll_px_offset_for_scrollbar().y.as_f32()).max(0.0);
        if (offset - in_item) > 0.0 {
            return offset;
        }
        return crate::theme::TIMELINE_ROW_HEIGHT_HINT + in_item;
    }
    f32::INFINITY
}

pub(crate) fn entry_identity(
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    index: usize,
    offset: gpui::Pixels,
) -> Option<(String, Option<usize>, gpui::Pixels)> {
    if entries.is_empty() {
        return None;
    }
    let entry_index = index.min(entries.len().saturating_sub(1));
    let entry = entries.get(entry_index)?;
    let row = rows.get(entry.row_index)?;
    Some((row_id(row), entry.block_index, offset))
}

pub(crate) fn entry_position(
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    row: &str,
    block: Option<usize>,
) -> Option<usize> {
    if let Some(index) = entry_position_exact(entries, rows, row, block) {
        return Some(index);
    }
    entries.iter().position(|entry| {
        rows.get(entry.row_index)
            .is_some_and(|value| row_id(value) == row)
    })
}

pub(crate) fn entry_position_exact(
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    row: &str,
    block: Option<usize>,
) -> Option<usize> {
    entries.iter().position(|entry| {
        rows.get(entry.row_index)
            .is_some_and(|value| row_id(value) == row && entry.block_index == block)
    })
}

pub(crate) fn entry_position_last_block(
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    row: &str,
) -> Option<usize> {
    let row_index = rows.iter().position(|value| row_id(value) == row)?;
    entries
        .iter()
        .rposition(|entry| entry.row_index == row_index)
}

pub(crate) fn restore_place(
    list: &ListState,
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    thread_loaded: bool,
    header_offset: usize,
    place: &KeptPlace,
) -> bool {
    if place.first_row.is_empty() {
        list.scroll_to(ListOffset {
            item_ix: header_offset,
            offset_in_item: px(0.0),
        });
        return true;
    }
    if let Some(index) = entry_position_exact(entries, rows, &place.first_row, place.block_index) {
        list.scroll_to(ListOffset {
            item_ix: index.saturating_add(header_offset),
            offset_in_item: px(place.offset.max(0) as f32),
        });
        return true;
    }
    let row_exists = rows.iter().any(|row| row_id(row) == place.first_row);
    if row_exists || !thread_loaded {
        return false;
    }
    if place.at_end {
        list.scroll_to_end();
    }
    true
}

pub(crate) fn restore_parsed_place(
    list: &ListState,
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    header_offset: usize,
    place: &KeptPlace,
) -> bool {
    let target = entry_position_exact(entries, rows, &place.first_row, place.block_index)
        .or_else(|| entry_position_last_block(entries, rows, &place.first_row));
    let Some(index) = target else {
        return false;
    };
    list.scroll_to(ListOffset {
        item_ix: index.saturating_add(header_offset),
        offset_in_item: px(place.offset.max(0) as f32),
    });
    true
}

pub(crate) fn place_from_top(
    entries: &[TimelineEntry],
    rows: &[TimelineRow],
    top: ListOffset,
) -> (String, Option<usize>, i32) {
    if entries.is_empty() {
        return (String::new(), None, 0);
    }
    let index = top.item_ix.min(entries.len().saturating_sub(1));
    let entry = entries.get(index);
    let id = entry
        .and_then(|entry| rows.get(entry.row_index))
        .map(row_id)
        .unwrap_or_default();
    let block_index = entry.and_then(|entry| entry.block_index);
    let offset = if top.item_ix >= entries.len() {
        0
    } else {
        top.offset_in_item.as_f32().round() as i32
    };
    (id, block_index, offset)
}

pub(crate) struct GpuiClipboard<'a> {
    pub(crate) app: &'a App,
}

pub(crate) fn verify_clipboard_write(
    expected: &str,
    read_back: Option<&str>,
    async_wayland: bool,
) -> Result<(), String> {
    if read_back == Some(expected) {
        return Ok(());
    }
    // Wayland delivers selection offers asynchronously on a later compositor round trip.
    if async_wayland {
        return Ok(());
    }
    Err(texts::TIMELINE_COPY_REFUSED_REASON.to_string())
}

pub(crate) fn is_async_wayland_clipboard(system: Option<WindowSystem>) -> bool {
    system == Some(WindowSystem::Wayland)
}

impl ClipboardPort for GpuiClipboard<'_> {
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.app
            .write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        let read_back = self.app.read_from_clipboard().and_then(|item| item.text());
        verify_clipboard_write(
            text,
            read_back.as_deref(),
            is_async_wayland_clipboard(window_system_for_app(self.app)),
        )
    }
}

pub(crate) fn clock_style(cx: &App) -> ClockStyle {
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

pub(crate) fn note_text(note: ThreadNote) -> &'static str {
    match note {
        ThreadNote::Loading => texts::TIMELINE_LOADING_NOTE,
        ThreadNote::Syncing => texts::TIMELINE_SYNCING_NOTE,
        ThreadNote::Failed => texts::TIMELINE_FAILED_NOTE,
    }
}

pub(crate) fn centered_note(
    theme: &Theme,
    selector: &'static str,
    text: &'static str,
) -> gpui::Div {
    centered_row(crate::timeline_row_view::note_line(theme, selector, text))
}

pub(crate) fn centered_row(child: impl IntoElement) -> gpui::Div {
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

pub(crate) fn note_row(child: impl IntoElement) -> gpui::Div {
    div()
        .debug_selector(|| "timeline-note-row".to_string())
        .flex()
        .flex_none()
        .w_full()
        .items_center()
        .justify_center()
        .py(px(CONTENT_GAP))
        .text_size(px(TEXT_SIZE_BODY))
        .child(child)
}

#[cfg(test)]
mod tests {
    use gpui::FontWeight;

    use super::*;

    #[test]
    fn z6_text_height_cache_keys_text_width_font_and_scale() {
        let mut cache = TextHeightCache::new();
        let text = Arc::<str>::from("hello");
        let font = Font::default();
        let mut shapes = 0usize;
        let first = cache.height("u1", &text, 100.0, &font, 1.0, || {
            shapes += 1;
            20.0
        });
        let second = cache.height("u1", &text, 100.0, &font, 1.0, || {
            shapes += 1;
            99.0
        });
        assert_eq!((first, second, shapes), (20.0, 20.0, 1));
        let wider = cache.height("u1", &text, 120.0, &font, 1.0, || {
            shapes += 1;
            40.0
        });
        let mut bold_font = font.clone();
        bold_font.weight = FontWeight::BOLD;
        let bold = cache.height("u1", &text, 120.0, &bold_font, 1.0, || {
            shapes += 1;
            50.0
        });
        let scaled = cache.height("u1", &text, 120.0, &bold_font, 2.0, || {
            shapes += 1;
            60.0
        });
        let other_text = Arc::<str>::from("world");
        let changed = cache.height("u1", &other_text, 120.0, &bold_font, 2.0, || {
            shapes += 1;
            70.0
        });
        assert_eq!(
            (wider, bold, scaled, changed, shapes),
            (40.0, 50.0, 60.0, 70.0, 5)
        );
    }

    #[test]
    fn b31_distance_from_top_accounts_for_header_when_item_one_is_at_top() {
        let list = ListState::new(
            5,
            gpui::ListAlignment::Top,
            px(crate::theme::TIMELINE_END_BAND),
        )
        .with_uniform_item_height(px(crate::theme::TIMELINE_ROW_HEIGHT_HINT));
        list.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(10.0),
        });
        let near = distance_from_top(&list, 5);
        assert!(
            (near - (crate::theme::TIMELINE_ROW_HEIGHT_HINT + 10.0)).abs() < 0.1,
            "expected item 1 offset to include header height, got {near}"
        );
        assert!(near <= crate::theme::TIMELINE_HISTORY_TOP_BAND);

        list.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(60.0),
        });
        assert!(distance_from_top(&list, 5) > crate::theme::TIMELINE_HISTORY_TOP_BAND);

        list.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(0.0),
        });
        assert!(distance_from_top(&list, 5).is_infinite());
    }

    #[test]
    fn e19_clipboard_write_accepts_match_and_rejects_refusal_off_wayland() {
        assert_eq!(
            verify_clipboard_write("hello", Some("hello"), false),
            Ok(())
        );
        assert_eq!(
            verify_clipboard_write("hello", None, false),
            Err(texts::TIMELINE_COPY_REFUSED_REASON.to_string())
        );
        assert_eq!(
            verify_clipboard_write("hello", Some("stale"), false),
            Err(texts::TIMELINE_COPY_REFUSED_REASON.to_string())
        );
    }

    #[test]
    fn e19_clipboard_write_accepts_async_wayland_before_selection_echo() {
        assert_eq!(verify_clipboard_write("hello", None, true), Ok(()));
        assert_eq!(
            verify_clipboard_write("hello", Some("previous"), true),
            Ok(())
        );
        assert_eq!(verify_clipboard_write("hello", Some("hello"), true), Ok(()));
        assert!(is_async_wayland_clipboard(Some(WindowSystem::Wayland)));
        assert!(!is_async_wayland_clipboard(Some(WindowSystem::X11)));
        assert!(!is_async_wayland_clipboard(Some(WindowSystem::Windows)));
        assert!(!is_async_wayland_clipboard(Some(WindowSystem::MacOs)));
        assert!(!is_async_wayland_clipboard(None));
    }
}
