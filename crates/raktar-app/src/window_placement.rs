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

/// Which placement fields the platform lets the app choose and read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementMode {
    PositionAndSize,
    SizeOnly,
}

/// Stored window placement record with optional coordinates for Wayland.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedPlacement {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl SavedPlacement {
    pub fn is_valid(&self) -> bool {
        self.width >= WINDOW_MIN_WIDTH
            && self.height >= WINDOW_MIN_HEIGHT
            && self.x.is_some() == self.y.is_some()
    }

    pub fn from_placement(placement: Placement, mode: PlacementMode) -> Self {
        let (x, y) = match mode {
            PlacementMode::PositionAndSize => (Some(placement.x), Some(placement.y)),
            PlacementMode::SizeOnly => (None, None),
        };
        Self {
            x,
            y,
            width: placement.width,
            height: placement.height,
            maximized: placement.maximized,
        }
    }

    pub fn into_placement(self) -> Placement {
        Placement {
            x: self.x.unwrap_or(0),
            y: self.y.unwrap_or(0),
            width: self.width,
            height: self.height,
            maximized: self.maximized,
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
    let saved = saved
        .map(|placement| SavedPlacement::from_placement(placement, PlacementMode::PositionAndSize));
    initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        free_area,
        main_display,
        saved,
        displays,
    )
}

/// Placement of the main window on start for the active placement mode.
pub fn initial_placement_for_mode(
    mode: PlacementMode,
    free_area: Option<Rect>,
    main_display: Option<Rect>,
    saved: Option<SavedPlacement>,
    displays: &[Rect],
) -> Placement {
    match mode {
        PlacementMode::PositionAndSize => {
            let restored = saved
                .filter(SavedPlacement::is_valid)
                .filter(|record| record.x.is_some() && record.y.is_some())
                .map(SavedPlacement::into_placement)
                .filter(|placement| fits_one_display(&placement.rect(), displays));
            restored.unwrap_or_else(|| first_start_placement(free_area, main_display))
        }
        PlacementMode::SizeOnly => {
            let restored = saved
                .filter(SavedPlacement::is_valid)
                .filter(|record| size_fits_one_display(record.width, record.height, displays))
                .map(|record| Placement {
                    x: 0,
                    y: 0,
                    width: record.width,
                    height: record.height,
                    maximized: record.maximized,
                });
            restored.unwrap_or_else(|| {
                let primary = main_display.or_else(|| displays.first().copied());
                let first = first_start_placement(free_area, primary);
                Placement {
                    x: 0,
                    y: 0,
                    width: first.width,
                    height: first.height,
                    maximized: false,
                }
            })
        }
    }
}

/// Whether the window size fits one display with the edge allowance of B8.
pub fn size_fits_one_display(width: i32, height: i32, displays: &[Rect]) -> bool {
    displays.iter().any(|display| {
        width <= display.width.saturating_add(DISPLAY_EDGE_ALLOWANCE)
            && height <= display.height.saturating_add(DISPLAY_EDGE_ALLOWANCE)
    })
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
    mode: PlacementMode,
    dirty: bool,
    due_at: Option<Duration>,
}

impl PlacementTracker {
    pub fn new(placement: Placement) -> Self {
        Self::new_with_mode(placement, PlacementMode::PositionAndSize)
    }

    pub fn new_with_mode(placement: Placement, mode: PlacementMode) -> Self {
        Self {
            placement,
            mode,
            dirty: false,
            due_at: None,
        }
    }

    pub fn mode(&self) -> PlacementMode {
        self.mode
    }

    pub fn saved_record(&self, placement: Placement) -> SavedPlacement {
        SavedPlacement::from_placement(placement, self.mode)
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

    fn rect(width: i32, height: i32) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    fn saved(
        x: Option<i32>,
        y: Option<i32>,
        width: i32,
        height: i32,
        maximized: bool,
    ) -> SavedPlacement {
        SavedPlacement {
            x,
            y,
            width,
            height,
            maximized,
        }
    }

    fn restore_mode(
        mode: PlacementMode,
        area: Option<Rect>,
        saved_record: Option<SavedPlacement>,
        displays: &[Rect],
    ) -> Placement {
        initial_placement_for_mode(mode, area, area, saved_record, displays)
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

    #[test]
    fn b76_a40_wayland_restores_size_and_maximized_ignoring_saved_position() {
        let laptop = rect(1280, 800);
        let with_position = saved(Some(90), Some(10), 1260, 790, false);
        assert_eq!(
            restore_mode(
                PlacementMode::PositionAndSize,
                Some(laptop),
                Some(with_position),
                &[laptop]
            ),
            placement(90, 10, 1100, 780, false)
        );
        assert_eq!(
            restore_mode(
                PlacementMode::SizeOnly,
                Some(laptop),
                Some(with_position),
                &[laptop]
            ),
            placement(0, 0, 1260, 790, false)
        );
        let maximized_size_only = saved(None, None, 1260, 790, true);
        assert_eq!(
            restore_mode(
                PlacementMode::SizeOnly,
                Some(laptop),
                Some(maximized_size_only),
                &[laptop]
            ),
            placement(0, 0, 1260, 790, true)
        );
    }

    #[test]
    fn b76_a40_wayland_rejects_oversized_or_invalid_and_uses_first_display_when_primary_missing() {
        let laptop = rect(1280, 800);
        let oversized = saved(None, None, 1600, 1000, false);
        assert_eq!(
            restore_mode(PlacementMode::SizeOnly, None, Some(oversized), &[laptop]),
            placement(0, 0, 1100, 780, false)
        );
        let too_small = saved(None, None, 399, 600, true);
        assert_eq!(
            restore_mode(PlacementMode::SizeOnly, None, Some(too_small), &[laptop]),
            placement(0, 0, 1100, 780, false)
        );
        let small = rect(1024, 720);
        assert_eq!(
            restore_mode(PlacementMode::SizeOnly, None, None, &[small]),
            placement(0, 0, 1024, 720, false)
        );
    }

    #[test]
    fn b76_stored_data_loads_frozen_v0_1_0_json_and_writes_size_only_on_wayland() {
        let frozen_v0_1_0 = r#"{"x":90,"y":10,"width":1260,"height":790,"maximized":false}"#;
        let loaded: SavedPlacement =
            serde_json::from_str(frozen_v0_1_0).expect("parse v0.1.0 placement");
        assert!(loaded.is_valid());
        assert_eq!(loaded, saved(Some(90), Some(10), 1260, 790, false));
        let (wide, laptop) = (display(), rect(1280, 800));
        assert_eq!(
            restore_mode(
                PlacementMode::PositionAndSize,
                Some(wide),
                Some(loaded),
                &[wide]
            ),
            placement(90, 10, 1260, 790, false)
        );
        assert_eq!(
            restore_mode(
                PlacementMode::SizeOnly,
                Some(laptop),
                Some(loaded),
                &[laptop]
            ),
            placement(0, 0, 1260, 790, false)
        );
        let size_only = SavedPlacement::from_placement(
            placement(90, 10, 1260, 790, true),
            PlacementMode::SizeOnly,
        );
        let serialized = serde_json::to_string(&size_only).expect("serialize size-only placement");
        assert!(!serialized.contains("\"x\"") && !serialized.contains("\"y\""));
        let round_tripped: SavedPlacement =
            serde_json::from_str(&serialized).expect("parse size-only placement");
        assert_eq!(round_tripped, size_only);
        assert!(round_tripped.is_valid());
        assert_eq!(
            restore_mode(
                PlacementMode::PositionAndSize,
                Some(wide),
                Some(round_tripped),
                &[wide]
            ),
            first_start(wide)
        );
        let only_x: SavedPlacement =
            serde_json::from_str(r#"{"x":90,"width":1260,"height":790,"maximized":false}"#)
                .expect("parse x-only placement");
        let only_y: SavedPlacement =
            serde_json::from_str(r#"{"y":10,"width":1260,"height":790,"maximized":false}"#)
                .expect("parse y-only placement");
        assert!(!only_x.is_valid() && !only_y.is_valid());
        let unknown = r#"{"x":90,"y":10,"width":1260,"height":790,"maximized":false,"extra":1}"#;
        assert!(serde_json::from_str::<SavedPlacement>(unknown).is_err());
        let wayland_tracker = PlacementTracker::new_with_mode(
            placement(10, 20, 900, 700, true),
            PlacementMode::SizeOnly,
        );
        assert_eq!(wayland_tracker.mode(), PlacementMode::SizeOnly);
        assert_eq!(
            wayland_tracker.saved_record(placement(10, 20, 900, 700, true)),
            saved(None, None, 900, 700, true)
        );
        let default_tracker = PlacementTracker::new(placement(10, 20, 900, 700, false));
        assert_eq!(default_tracker.mode(), PlacementMode::PositionAndSize);
        assert_eq!(
            default_tracker.saved_record(placement(10, 20, 900, 700, false)),
            saved(Some(10), Some(20), 900, 700, false)
        );
    }
}
