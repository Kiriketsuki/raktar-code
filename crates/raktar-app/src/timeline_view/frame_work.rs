//! Per-frame work counters for keeping timeline frame cost bounded.

use std::cell::Cell;

use gpui::App;

use crate::main_window::MainWindow;

/// Counts of timeline work performed during one render pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimelineFrameWork {
    pub rows_visited: usize,
    pub rows_rendered: usize,
    pub link_sources_checked: usize,
    pub row_positions_copied: usize,
    pub approval_text_bytes_copied: usize,
    pub total_approval_text_bytes_copied: usize,
}

pub(crate) struct FrameWorkCounter {
    rows_visited: Cell<usize>,
    rows_rendered: Cell<usize>,
    link_sources_checked: Cell<usize>,
    row_positions_copied: Cell<usize>,
}

impl FrameWorkCounter {
    pub(crate) fn new() -> Self {
        Self {
            rows_visited: Cell::new(0),
            rows_rendered: Cell::new(0),
            link_sources_checked: Cell::new(0),
            row_positions_copied: Cell::new(0),
        }
    }

    pub(crate) fn reset(&self) {
        self.rows_visited.set(0);
        self.rows_rendered.set(0);
        self.link_sources_checked.set(0);
        self.row_positions_copied.set(0);
    }

    pub(crate) fn add_rows_visited(&self, count: usize) {
        self.rows_visited
            .set(self.rows_visited.get().saturating_add(count));
    }

    pub(crate) fn add_rows_rendered(&self, count: usize) {
        self.rows_rendered
            .set(self.rows_rendered.get().saturating_add(count));
    }

    pub(crate) fn add_link_sources_checked(&self, count: usize) {
        self.link_sources_checked
            .set(self.link_sources_checked.get().saturating_add(count));
    }

    #[allow(dead_code)]
    pub(crate) fn add_row_positions_copied(&self, count: usize) {
        self.row_positions_copied
            .set(self.row_positions_copied.get().saturating_add(count));
    }

    pub(crate) fn snapshot(&self) -> TimelineFrameWork {
        TimelineFrameWork {
            rows_visited: self.rows_visited.get(),
            rows_rendered: self.rows_rendered.get(),
            link_sources_checked: self.link_sources_checked.get(),
            row_positions_copied: self.row_positions_copied.get(),
            approval_text_bytes_copied: 0,
            total_approval_text_bytes_copied: 0,
        }
    }
}

impl MainWindow {
    /// Returns the timeline work counts from the most recent frame.
    pub fn timeline_frame_work(&self, cx: &App) -> TimelineFrameWork {
        self.timeline.read(cx).last_frame_work()
    }

    /// Marks the timeline view dirty so the next draw runs a full render pass.
    pub fn notify_timeline_frame(&self, cx: &mut App) {
        self.timeline.update(cx, |_, cx| cx.notify());
    }
}
