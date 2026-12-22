//! Per subscription output window with item and byte limits.

use std::collections::VecDeque;

use raktar_wire::{Envelope, EnvelopeKind, encode_socket};

use super::frames::CATALOG_STREAM;

pub(super) const SUBSCRIPTION_WINDOW_MAX_ITEMS: usize = 1_000;
pub(super) const SUBSCRIPTION_WINDOW_MAX_BYTES: usize = 8 * 1024 * 1024;
const PROJECT_CHANGE_PREFIX: &str = "project";
const THREAD_CHANGE_PREFIX: &str = "thread";
const CHANGE_FIELD: &str = "change";
const CHANGE_TYPE_FIELD: &str = "type";
const ID_FIELD: &str = "id";
const RECORD_FIELD: &str = "record";
const CURSOR_FIELD: &str = "cursor";

#[derive(Debug, Clone, PartialEq, Eq)]
enum RowKind {
    Project,
    Thread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CatalogRow {
    kind: RowKind,
    id: String,
}

struct WindowItem {
    frame: Envelope,
    bytes: usize,
    row: Option<CatalogRow>,
    cursor: u64,
}

enum RowResolution {
    Append,
    DropStale,
}

pub(super) enum WindowPush {
    Queued,
    StaleRow,
    Overflow,
}

pub(super) struct OutputWindow {
    items: VecDeque<WindowItem>,
    bytes: usize,
}

impl OutputWindow {
    pub(super) fn new() -> Self {
        Self {
            items: VecDeque::new(),
            bytes: 0,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.bytes = 0;
    }

    pub(super) fn push(&mut self, frame: Envelope) -> WindowPush {
        let Ok(encoded) = encode_socket(&frame) else {
            return WindowPush::Overflow;
        };
        let bytes = encoded.len();
        let row = catalog_row(&frame);
        if let Some((row_key, cursor)) = &row {
            match self.resolve_row(row_key, *cursor) {
                RowResolution::Append => {}
                RowResolution::DropStale => return WindowPush::StaleRow,
            }
        }
        if !self.fits(bytes) {
            return WindowPush::Overflow;
        }
        let cursor = row.as_ref().map_or(0, |(_, cursor)| *cursor);
        let row = row.map(|(row, _)| row);
        self.items.push_back(WindowItem {
            frame,
            bytes,
            row,
            cursor,
        });
        self.bytes += bytes;
        WindowPush::Queued
    }

    pub(super) fn pop_front(&mut self) -> Option<Envelope> {
        let item = self.items.pop_front()?;
        self.bytes = self.bytes.saturating_sub(item.bytes);
        Some(item.frame)
    }

    #[cfg(test)]
    pub(super) fn item_count(&self) -> usize {
        self.items.len()
    }

    #[cfg(test)]
    pub(super) fn byte_len(&self) -> usize {
        self.bytes
    }

    fn resolve_row(&mut self, row: &CatalogRow, cursor: u64) -> RowResolution {
        let Some(position) = self
            .items
            .iter()
            .position(|item| item.row.as_ref() == Some(row))
        else {
            return RowResolution::Append;
        };
        if self
            .items
            .get(position)
            .is_some_and(|item| item.cursor >= cursor)
        {
            return RowResolution::DropStale;
        }
        if let Some(removed) = self.items.remove(position) {
            self.bytes = self.bytes.saturating_sub(removed.bytes);
        }
        RowResolution::Append
    }

    fn fits(&self, extra_bytes: usize) -> bool {
        if self.items.len() >= SUBSCRIPTION_WINDOW_MAX_ITEMS {
            return false;
        }
        match self.bytes.checked_add(extra_bytes) {
            Some(total) => total <= SUBSCRIPTION_WINDOW_MAX_BYTES,
            None => false,
        }
    }
}

fn catalog_row(frame: &Envelope) -> Option<(CatalogRow, u64)> {
    if frame.kind != EnvelopeKind::Update || frame.name != CATALOG_STREAM {
        return None;
    }
    let cursor = frame.payload.get(CURSOR_FIELD)?.as_u64()?;
    let change = frame.payload.get(CHANGE_FIELD)?;
    let change_type = change.get(CHANGE_TYPE_FIELD)?.as_str()?;
    let kind = if change_type.starts_with(PROJECT_CHANGE_PREFIX) {
        RowKind::Project
    } else if change_type.starts_with(THREAD_CHANGE_PREFIX) {
        RowKind::Thread
    } else {
        return None;
    };
    let id = row_id(change)?;
    Some((
        CatalogRow {
            kind,
            id: id.to_string(),
        },
        cursor,
    ))
}

fn row_id(change: &serde_json::Value) -> Option<&str> {
    change
        .get(ID_FIELD)
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            change
                .get(RECORD_FIELD)
                .and_then(|record| record.get(ID_FIELD))
                .and_then(serde_json::Value::as_str)
        })
}

#[cfg(test)]
mod tests {
    use super::{
        OutputWindow, SUBSCRIPTION_WINDOW_MAX_BYTES, SUBSCRIPTION_WINDOW_MAX_ITEMS, WindowPush,
    };
    use raktar_wire::{Envelope, EnvelopeKind, encode_socket};
    use serde_json::json;

    const SUBSCRIPTION_ID: &str = "sub";
    const BIG_ID_BYTES: usize = 1_500_000;
    const BIG_ROW_PADDING: usize = 1_000;
    const THREAD_ROW_TYPE: &str = "thread-changed";
    const THREAD_ROW_ID: &str = "thread-1";

    fn update_frame(id: &str, cursor: u64) -> Envelope {
        Envelope::new(
            EnvelopeKind::Update,
            Some(id.to_string()),
            "catalog",
            json!({"cursor": cursor}),
        )
        .expect("update frame")
    }

    fn marker_frame(id: &str) -> Envelope {
        Envelope::new(
            EnvelopeKind::Marker,
            Some(id.to_string()),
            "catalog",
            json!({}),
        )
        .expect("marker frame")
    }

    fn thread_row_frame(cursor: u64, row_id: &str, padding: usize) -> Envelope {
        let change = json!({
            "type": THREAD_ROW_TYPE,
            "location": "active",
            "record": {"id": row_id, "pad": "p".repeat(padding)},
        });
        Envelope::new(
            EnvelopeKind::Update,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            json!({"cursor": cursor, "change": change}),
        )
        .expect("row frame")
    }

    fn queued(window: &mut OutputWindow, frame: Envelope) -> bool {
        matches!(window.push(frame), WindowPush::Queued)
    }

    #[test]
    fn b7_item_limit_allows_1000_waiting_items_and_fails_the_1001st() {
        let mut window = OutputWindow::new();
        let limit = u64::try_from(SUBSCRIPTION_WINDOW_MAX_ITEMS).expect("limit");
        for cursor in 0..limit {
            assert!(queued(&mut window, update_frame(SUBSCRIPTION_ID, cursor)));
        }
        assert_eq!(window.item_count(), SUBSCRIPTION_WINDOW_MAX_ITEMS);
        assert!(!queued(&mut window, update_frame(SUBSCRIPTION_ID, limit)));
    }

    #[test]
    fn b7_byte_limit_allows_8_mib_and_fails_the_next_item() {
        let id = format!("big-{}", "x".repeat(BIG_ID_BYTES));
        let frame_bytes = encode_socket(&update_frame(&id, 1))
            .expect("encode frame")
            .len();
        let fits = SUBSCRIPTION_WINDOW_MAX_BYTES / frame_bytes;
        assert!(fits < SUBSCRIPTION_WINDOW_MAX_ITEMS);
        let mut window = OutputWindow::new();
        for cursor in 1..=u64::try_from(fits).expect("fits") {
            assert!(queued(&mut window, update_frame(&id, cursor)));
        }
        assert!(window.byte_len() <= SUBSCRIPTION_WINDOW_MAX_BYTES);
        let next = u64::try_from(fits + 1).expect("next");
        assert!(!queued(&mut window, update_frame(&id, next)));
        assert_eq!(window.item_count(), fits);
    }

    #[test]
    fn b7_newer_catalog_row_replaces_older_waiting_row_and_frees_its_bytes() {
        let mut window = OutputWindow::new();
        window.push(update_frame(SUBSCRIPTION_ID, 1));
        window.push(thread_row_frame(2, THREAD_ROW_ID, BIG_ROW_PADDING));
        window.push(update_frame(SUBSCRIPTION_ID, 3));
        let bytes_before = window.byte_len();
        assert!(queued(&mut window, thread_row_frame(4, THREAD_ROW_ID, 0)));
        assert_eq!(window.item_count(), 3);
        assert!(window.byte_len() < bytes_before);
        let cursors: Vec<u64> = std::iter::from_fn(|| window.pop_front())
            .map(|frame| frame.payload["cursor"].as_u64().expect("cursor"))
            .collect();
        assert_eq!(cursors, vec![1, 3, 4]);
    }

    #[test]
    fn b7_older_catalog_row_never_replaces_a_newer_waiting_row() {
        let mut window = OutputWindow::new();
        window.push(thread_row_frame(5, THREAD_ROW_ID, 0));
        let bytes_before = window.byte_len();
        let stale = thread_row_frame(4, THREAD_ROW_ID, BIG_ROW_PADDING);
        assert!(matches!(window.push(stale), WindowPush::StaleRow));
        assert_eq!(window.item_count(), 1);
        assert_eq!(window.byte_len(), bytes_before);
        let frame = window.pop_front().expect("waiting row");
        assert_eq!(frame.payload["cursor"], 5);
    }

    #[test]
    fn a23_b7_marker_is_not_dropped_by_catalog_row_replacement() {
        let mut window = OutputWindow::new();
        window.push(thread_row_frame(1, THREAD_ROW_ID, 0));
        window.push(marker_frame(SUBSCRIPTION_ID));
        assert!(queued(
            &mut window,
            thread_row_frame(3, THREAD_ROW_ID, BIG_ROW_PADDING)
        ));
        assert_eq!(window.item_count(), 2);
        let frames: Vec<_> = std::iter::from_fn(|| window.pop_front()).collect();
        assert_eq!(frames[0].kind, EnvelopeKind::Marker);
        assert_eq!(frames[1].payload["cursor"], 3);
    }

    #[test]
    fn a23_b7_marker_fits_when_window_has_room_and_overflows_when_full() {
        let limit = u64::try_from(SUBSCRIPTION_WINDOW_MAX_ITEMS).expect("limit");
        let mut room = OutputWindow::new();
        for cursor in 0..limit - 1 {
            assert!(queued(&mut room, update_frame(SUBSCRIPTION_ID, cursor)));
        }
        assert!(queued(&mut room, marker_frame(SUBSCRIPTION_ID)));
        assert_eq!(room.item_count(), SUBSCRIPTION_WINDOW_MAX_ITEMS);

        let mut full = OutputWindow::new();
        for cursor in 0..limit {
            assert!(queued(&mut full, update_frame(SUBSCRIPTION_ID, cursor)));
        }
        assert!(matches!(
            full.push(marker_frame(SUBSCRIPTION_ID)),
            WindowPush::Overflow
        ));
        assert_eq!(full.item_count(), SUBSCRIPTION_WINDOW_MAX_ITEMS);
    }
}
