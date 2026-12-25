//! Per-frame work counters for keeping timeline frame cost bounded.

use std::cell::Cell;

use gpui::App;

use crate::main_window::MainWindow;

/// Counts of timeline work performed during one render pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimelineFrameWork {
    pub rows_visited: usize,
    pub rows_rendered: usize,
    pub run_lookups: usize,
    pub link_sources_checked: usize,
    pub approval_text_bytes_copied: usize,
    pub total_approval_text_bytes_copied: usize,
}

pub(crate) struct FrameWorkCounter {
    rows_visited: Cell<usize>,
    rows_rendered: Cell<usize>,
    run_lookups: Cell<usize>,
    link_sources_checked: Cell<usize>,
}

impl FrameWorkCounter {
    pub(crate) fn new() -> Self {
        Self {
            rows_visited: Cell::new(0),
            rows_rendered: Cell::new(0),
            run_lookups: Cell::new(0),
            link_sources_checked: Cell::new(0),
        }
    }

    pub(crate) fn reset(&self) {
        self.rows_visited.set(0);
        self.rows_rendered.set(0);
        self.run_lookups.set(0);
        self.link_sources_checked.set(0);
    }

    pub(crate) fn add_rows_visited(&self, count: usize) {
        self.rows_visited
            .set(self.rows_visited.get().saturating_add(count));
    }

    pub(crate) fn add_rows_rendered(&self, count: usize) {
        self.rows_rendered
            .set(self.rows_rendered.get().saturating_add(count));
    }

    pub(crate) fn add_run_lookups(&self, count: usize) {
        self.run_lookups
            .set(self.run_lookups.get().saturating_add(count));
    }

    pub(crate) fn add_link_sources_checked(&self, count: usize) {
        self.link_sources_checked
            .set(self.link_sources_checked.get().saturating_add(count));
    }

    pub(crate) fn snapshot(&self) -> TimelineFrameWork {
        TimelineFrameWork {
            rows_visited: self.rows_visited.get(),
            rows_rendered: self.rows_rendered.get(),
            run_lookups: self.run_lookups.get(),
            link_sources_checked: self.link_sources_checked.get(),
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

    /// Returns whether the selection snapshot shares the timeline row positions map.
    pub fn timeline_row_positions_shared(&self, cx: &App) -> bool {
        self.timeline.read(cx).row_positions_shared()
    }

    /// Marks the timeline view dirty so the next draw runs a full render pass.
    pub fn notify_timeline_frame(&self, cx: &mut App) {
        self.timeline.update(cx, |_, cx| cx.notify());
    }
}
