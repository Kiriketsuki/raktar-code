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

    fn has_size(&self) -> bool {
        self.width > 0 && self.height > 0
    }
}

fn center_offset(outer: i32, inner: i32) -> i32 {
    outer.saturating_sub(inner).max(0) / 2
}

/// Placement of the main window on start of spec 08 B6, B8 and E1.
///
/// A saved placement wins only when it fits one connected display.
/// The first start uses the free area of the main display.
pub fn initial_placement(
    free_area: Option<Rect>,
    main_display: Option<Rect>,
    saved: Option<Placement>,
    displays: &[Rect],
) -> Placement {
    let restored = saved
        .filter(Placement::is_valid)
        .filter(|placement| fits_one_display(&placement.rect(), displays));
    restored.unwrap_or_else(|| first_start_placement(free_area, main_display))
}

fn first_start_placement(free_area: Option<Rect>, main_display: Option<Rect>) -> Placement {
    let Some(display) = main_display.filter(Rect::has_size) else {
        return Placement {
            x: 0,
            y: 0,
            width: WINDOW_DEFAULT_WIDTH,
            height: WINDOW_DEFAULT_HEIGHT,
            maximized: false,
        };
    };
    let area = free_area.filter(Rect::has_size).unwrap_or(display);
    let width = WINDOW_DEFAULT_WIDTH.min(area.width).max(WINDOW_MIN_WIDTH);
    let height = WINDOW_DEFAULT_HEIGHT
        .min(area.height)
        .max(WINDOW_MIN_HEIGHT);
    Placement {
        x: area.x.saturating_add(center_offset(area.width, width)),
        y: area.y.saturating_add(center_offset(area.height, height)),
        width,
        height,
        maximized: false,
    }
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

    fn first_start(area: Rect) -> Placement {
        initial_placement(Some(area), Some(display()), None, &[])
    }

    fn restore(saved: Option<Placement>, displays: &[Rect]) -> Placement {
        initial_placement(Some(display()), Some(display()), saved, displays)
    }

    #[test]
    fn b6_a3_e1_default_and_minimum_sizes_match_the_spec() {
        let default = first_start(display());
        assert_eq!(
            (default.x, default.y, default.width, default.height),
            (410, 150, 1100, 780)
        );
        assert_eq!((WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT), (400, 360));
        assert!(!default.maximized);
        assert_eq!(
            initial_placement(None, None, None, &[]),
            placement(0, 0, 1100, 780, false)
        );
    }

    #[test]
    fn b7_save_waits_500_ms_and_a_new_change_restarts_the_delay() {
        let mut tracker = PlacementTracker::new(first_start(display()));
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
        let mut tracker = PlacementTracker::new(first_start(display()));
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
        assert_eq!(restore(Some(inside), &displays), inside);
        let outside = placement(1920 - 2, 0, 800, 600, false);
        assert_eq!(restore(Some(outside), &displays), first_start(display()));
        let maximized = placement(100, 120, 900, 700, true);
        let restored = restore(Some(maximized), &[display()]);
        assert!(restored.maximized);
        assert_eq!((restored.x, restored.y), (100, 120));
        assert_eq!((restored.width, restored.height), (900, 700));
        let default = first_start(display());
        assert_eq!(restore(None, &[display()]), default);
        assert_eq!(
            restore(Some(placement(5000, 5000, 800, 600, false)), &[display()]),
            default
        );
        assert_eq!(
            restore(Some(placement(0, 0, 399, 600, false)), &[display()]),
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
            initial_placement(Some(primary), Some(primary), Some(fits), &displays),
            fits
        );
        let crosses_left_edge = placement(-1922, 100, 800, 600, false);
        assert_eq!(
            initial_placement(
                Some(primary),
                Some(primary),
                Some(crosses_left_edge),
                &displays
            ),
            first_start(primary)
        );
    }

    #[test]
    fn e1_a_record_below_the_minimum_size_is_invalid() {
        assert!(!placement(0, 0, 399, 400, false).is_valid());
        assert!(!placement(0, 0, 500, 359, false).is_valid());
        assert!(placement(0, 0, 400, 360, false).is_valid());
    }

    #[test]
    fn b6_a3_free_area_cuts_the_window_and_centers_it() {
        let cases = [
            (1366, 728, (133, 0, 1100, 728)),
            (1024, 728, (0, 0, 1024, 728)),
        ];
        for (width, height, expected) in cases {
            let area = Rect {
                x: 0,
                y: 0,
                width,
                height,
            };
            let placed = first_start(area);
            assert_eq!((placed.x, placed.y, placed.width, placed.height), expected);
            assert!(placed.x.saturating_add(placed.width) <= area.right());
            assert!(placed.y.saturating_add(placed.height) <= area.bottom());
        }
    }

    #[test]
    fn b6_a3_free_area_below_minimum_keeps_minimum_at_top_left() {
        let area = Rect {
            x: 10,
            y: 20,
            width: 320,
            height: 240,
        };
        assert_eq!(first_start(area), placement(10, 20, 400, 360, false));
    }

    #[test]
    fn b6_e1_missing_or_zero_free_area_uses_whole_display() {
        let main = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 768,
        };
        let expected = placement(133, 0, 1100, 768, false);
        assert_eq!(initial_placement(None, Some(main), None, &[]), expected);
        let zero = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        assert_eq!(
            initial_placement(Some(zero), Some(main), None, &[]),
            expected
        );
    }

    #[test]
    fn b6_e1_negative_origin_free_area_centers_within_it() {
        let area = Rect {
            x: -1366,
            y: 0,
            width: 1366,
            height: 728,
        };
        assert_eq!(first_start(area), placement(-1233, 0, 1100, 728, false));
    }

    #[test]
    fn b8_e1_saved_larger_display_placement_opens_like_first_start() {
        let small = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 768,
        };
        let free = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
        };
        let saved = placement(0, 0, 1600, 1000, false);
        assert_eq!(
            initial_placement(Some(free), Some(small), Some(saved), &[small]),
            placement(133, 0, 1100, 728, false)
        );
    }
}
