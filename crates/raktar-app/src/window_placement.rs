//! Window size, placement and save rules of spec 08 B6 to B8, E1 and E15.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::theme::{
    WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};

pub const PLACEMENT_SAVE_DELAY: Duration = Duration::from_millis(500);
pub const DISPLAY_EDGE_ALLOWANCE: i32 = 1;

/// One window placement record in logical pixels and its device JSON file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Placement {
    pub fn is_valid(&self) -> bool {
        self.width >= WINDOW_MIN_WIDTH && self.height >= WINDOW_MIN_HEIGHT
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// A plain rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }
}

/// Default placement of B6 and E1, centered when the display is larger.
/// The size stays the default and the top left corner stays on the display.
pub fn default_placement(primary_display: Option<Rect>) -> Placement {
    let (x, y) = match primary_display {
        Some(display) => (
            display
                .x
                .saturating_add(center_offset(display.width, WINDOW_DEFAULT_WIDTH)),
            display
                .y
                .saturating_add(center_offset(display.height, WINDOW_DEFAULT_HEIGHT)),
        ),
        None => (0, 0),
    };
    Placement {
        x,
        y,
        width: WINDOW_DEFAULT_WIDTH,
        height: WINDOW_DEFAULT_HEIGHT,
        maximized: false,
    }
}

fn center_offset(outer: i32, inner: i32) -> i32 {
    outer.saturating_sub(inner).max(0) / 2
}

/// Restore a saved placement only when it fits one connected display. Spec 08 B8 and E1.
pub fn restore_placement(
    record: Option<Placement>,
    displays: &[Rect],
    primary_display: Option<Rect>,
) -> Placement {
    record
        .filter(Placement::is_valid)
        .filter(|placement| fits_one_display(&placement.rect(), displays))
        .unwrap_or_else(|| default_placement(primary_display))
}

/// Whether the whole rectangle fits one display with the one pixel edge allowance of B8.
pub fn fits_one_display(rect: &Rect, displays: &[Rect]) -> bool {
    displays.iter().any(|display| fits_display(rect, display))
}

fn fits_display(rect: &Rect, display: &Rect) -> bool {
    let left = display.x.saturating_sub(DISPLAY_EDGE_ALLOWANCE);
    let top = display.y.saturating_sub(DISPLAY_EDGE_ALLOWANCE);
    let right = display.right().saturating_add(DISPLAY_EDGE_ALLOWANCE);
    let bottom = display.bottom().saturating_add(DISPLAY_EDGE_ALLOWANCE);
    rect.x >= left && rect.y >= top && rect.right() <= right && rect.bottom() <= bottom
}

/// Pure save scheduler and current placement of one main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementTracker {
    placement: Placement,
    dirty: bool,
    due_at: Option<Duration>,
}

impl PlacementTracker {
    pub fn new(placement: Placement) -> Self {
        Self {
            placement,
            dirty: false,
            due_at: None,
        }
    }

    pub fn placement(&self) -> Placement {
        self.placement
    }

    pub fn has_pending_save(&self) -> bool {
        self.dirty
    }

    /// Record new bounds and start the 500 millisecond save delay of B7.
    pub fn bounds_changed(&mut self, bounds: Rect, maximized: bool, now: Duration) {
        self.placement = placement_from_bounds(bounds, maximized);
        self.dirty = true;
        self.due_at = Some(now.saturating_add(PLACEMENT_SAVE_DELAY));
    }

    /// Return the placement record when the save delay has ended.
    pub fn take_due_record(&mut self, now: Duration) -> Option<Placement> {
        if !self.dirty || now < self.due_at? {
            return None;
        }
        self.due_at = None;
        Some(self.placement)
    }

    /// Mark the current placement as written.
    pub fn mark_saved(&mut self) {
        self.dirty = false;
        self.due_at = None;
    }

    /// Retry a failed placement write after the save delay.
    pub fn retry_after_failure(&mut self, now: Duration) {
        if self.dirty {
            self.due_at = Some(now.saturating_add(PLACEMENT_SAVE_DELAY));
        }
    }

    /// Record the bounds of a closing window and return the record to write at once.
    pub fn close_record(&mut self, bounds: Rect, maximized: bool) -> Placement {
        self.placement = placement_from_bounds(bounds, maximized);
        self.dirty = true;
        self.due_at = None;
        self.placement
    }

    /// Return the pending record to write when the app quits. Spec 08 B7 and E15.
    pub fn flush_on_quit(&mut self) -> Option<Placement> {
        self.due_at = None;
        if self.dirty {
            Some(self.placement)
        } else {
            None
        }
    }
}

fn placement_from_bounds(bounds: Rect, maximized: bool) -> Placement {
    Placement {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width.max(WINDOW_MIN_WIDTH),
        height: bounds.height.max(WINDOW_MIN_HEIGHT),
        maximized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    fn placement(x: i32, y: i32, width: i32, height: i32, maximized: bool) -> Placement {
        Placement {
            x,
            y,
            width,
            height,
            maximized,
        }
    }

    #[test]
    fn b6_a3_e1_default_and_minimum_sizes_match_the_spec() {
        let default = default_placement(Some(display()));
        assert_eq!(
            (default.x, default.y, default.width, default.height),
            (410, 150, 1100, 780)
        );
        assert_eq!((WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT), (400, 360));
        assert!(!default.maximized);
        assert_eq!(default_placement(None).x, 0);
    }

    #[test]
    fn b7_save_waits_500_ms_and_a_new_change_restarts_the_delay() {
        let mut tracker = PlacementTracker::new(default_placement(Some(display())));
        let bounds = |x, width| Rect {
            x,
            y: 100,
            width,
            height: 700,
        };
        tracker.bounds_changed(bounds(10, 900), false, Duration::from_secs(1));
        assert!(tracker.has_pending_save());
        assert_eq!(tracker.take_due_record(Duration::from_millis(1499)), None);
        let due = tracker
            .take_due_record(Duration::from_millis(1500))
            .expect("due record");
        assert_eq!(due, placement(10, 100, 900, 700, false));
        tracker.mark_saved();
        assert!(!tracker.has_pending_save());
        assert_eq!(tracker.take_due_record(Duration::from_secs(10)), None);
        tracker.bounds_changed(bounds(20, 500), false, Duration::from_millis(100));
        tracker.bounds_changed(bounds(30, 600), true, Duration::from_millis(300));
        assert_eq!(tracker.take_due_record(Duration::from_millis(700)), None);
        assert_eq!(
            tracker.take_due_record(Duration::from_millis(800)),
            Some(placement(30, 100, 600, 700, true))
        );
    }

    #[test]
    fn b7_e15_a20_flush_on_quit_and_close_use_the_latest_bounds() {
        let mut tracker = PlacementTracker::new(default_placement(Some(display())));
        tracker.bounds_changed(
            Rect {
                x: 50,
                y: 60,
                width: 700,
                height: 600,
            },
            false,
            Duration::from_millis(100),
        );
        assert_eq!(
            tracker.flush_on_quit(),
            Some(placement(50, 60, 700, 600, false))
        );
        tracker.mark_saved();
        assert_eq!(tracker.flush_on_quit(), None);
        let saved = tracker.close_record(
            Rect {
                x: 80,
                y: 90,
                width: 800,
                height: 650,
            },
            true,
        );
        assert_eq!(saved, placement(80, 90, 800, 650, true));
        assert_eq!(tracker.take_due_record(Duration::from_secs(5)), None);
    }

    #[test]
    fn b8_a4_e1_restore_checks_display_fit_edge_allowance_and_maximized() {
        let displays = [
            display(),
            Rect {
                x: 1920,
                y: 0,
                width: 1280,
                height: 1024,
            },
        ];
        let inside = placement(1920 - 1, 0, 800, 600, false);
        assert_eq!(
            restore_placement(Some(inside), &displays, Some(display())),
            inside
        );
        let outside = placement(1920 - 2, 0, 800, 600, false);
        assert_eq!(
            restore_placement(Some(outside), &displays, Some(display())),
            default_placement(Some(display()))
        );
        let maximized = placement(100, 120, 900, 700, true);
        let restored = restore_placement(Some(maximized), &[display()], None);
        assert!(restored.maximized);
        assert_eq!((restored.x, restored.y), (100, 120));
        assert_eq!((restored.width, restored.height), (900, 700));
        let default = default_placement(Some(display()));
        assert_eq!(
            restore_placement(None, &[display()], Some(display())),
            default
        );
        assert_eq!(
            restore_placement(
                Some(placement(5000, 5000, 800, 600, false)),
                &[display()],
                Some(display())
            ),
            default
        );
        assert_eq!(
            restore_placement(
                Some(placement(0, 0, 399, 600, false)),
                &[display()],
                Some(display())
            ),
            default
        );
    }

    #[test]
    fn b8_a4_restores_placement_on_a_display_left_of_the_primary_display() {
        let primary = display();
        let left_display = Rect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let displays = [primary, left_display];
        let fits = placement(-1400, 100, 800, 600, false);
        assert_eq!(
            restore_placement(Some(fits), &displays, Some(primary)),
            fits
        );
        let crosses_left_edge = placement(-1922, 100, 800, 600, false);
        assert_eq!(
            restore_placement(Some(crosses_left_edge), &displays, Some(primary)),
            default_placement(Some(primary))
        );
    }

    #[test]
    fn e1_a_record_below_the_minimum_size_is_invalid() {
        assert!(!placement(0, 0, 399, 400, false).is_valid());
        assert!(!placement(0, 0, 500, 359, false).is_valid());
        assert!(placement(0, 0, 400, 360, false).is_valid());
    }

    #[test]
    fn b6_r1_9_default_placement_keeps_the_top_left_corner_on_small_displays() {
        let small = Rect {
            x: 0,
            y: 0,
            width: 1024,
            height: 768,
        };
        let placement = default_placement(Some(small));
        assert_eq!((placement.x, placement.y), (0, 0));
        assert_eq!((placement.width, placement.height), (1100, 780));
        assert!(placement.x >= small.x && placement.y >= small.y);
        assert!(placement.x < small.right() && placement.y < small.bottom());
        let negative = Rect {
            x: -1920,
            y: -200,
            width: 1024,
            height: 768,
        };
        let placement = default_placement(Some(negative));
        assert_eq!((placement.x, placement.y), (-1920, -200));
        assert_eq!((placement.width, placement.height), (1100, 780));
        assert!(placement.x >= negative.x && placement.y >= negative.y);
        assert!(placement.x < negative.right() && placement.y < negative.bottom());
    }
}
