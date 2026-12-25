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
            let restored = saved.filter(SavedPlacement::is_valid).and_then(|record| {
                restore_position_and_size(record, free_area, main_display, displays)
            });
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

fn restore_position_and_size(
    record: SavedPlacement,
    free_area: Option<Rect>,
    main_display: Option<Rect>,
    displays: &[Rect],
) -> Option<Placement> {
    if record.x.is_some() && record.y.is_some() {
        let placement = record.into_placement();
        return fits_one_display(&placement.rect(), displays).then_some(placement);
    }
    let area = free_area
        .filter(Rect::has_size)
        .or_else(|| main_display.filter(Rect::has_size))?;
    let centered = center_saved_size(
        record.width,
        record.height,
        record.maximized,
        Some(area),
        main_display,
    );
    fits_display(&centered.rect(), &area).then_some(centered)
}

fn center_saved_size(
    width: i32,
    height: i32,
    maximized: bool,
    free_area: Option<Rect>,
    main_display: Option<Rect>,
) -> Placement {
    let area = free_area
        .filter(Rect::has_size)
        .or_else(|| main_display.filter(Rect::has_size));
    let (x, y) = match area {
        Some(area) => (
            area.x.saturating_add(center_offset(area.width, width)),
            area.y.saturating_add(center_offset(area.height, height)),
        ),
        None => (0, 0),
    };
    Placement {
        x,
        y,
        width,
        height,
        maximized,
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

/// Live window state used when settling the normal rectangle on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBoundsKind {
    Normal,
    Maximized,
    Fullscreen,
}

/// Pure save scheduler and current placement of one main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementTracker {
    placement: Placement,
    mode: PlacementMode,
    preserve_normal_bounds: bool,
    pending_initial_maximize_until: Option<Duration>,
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
            preserve_normal_bounds: false,
            pending_initial_maximize_until: None,
            dirty: false,
            due_at: None,
        }
    }

    /// Keep the settled normal rectangle across maximize and fullscreen states on X11. Spec 08 B7.
    pub fn with_preserve_normal_bounds(mut self, preserve: bool) -> Self {
        self.preserve_normal_bounds = preserve;
        self
    }

    /// Guard a deferred X11 startup maximize until the WM confirms it or the first delay passes.
    pub fn with_pending_initial_maximize(mut self, pending: bool) -> Self {
        self.set_pending_initial_maximize(pending, Duration::ZERO);
        self
    }

    pub fn set_pending_initial_maximize(&mut self, pending: bool, now: Duration) {
        self.pending_initial_maximize_until =
            pending.then(|| now.saturating_add(PLACEMENT_SAVE_DELAY));
    }

    pub fn preserves_normal_bounds(&self) -> bool {
        self.preserve_normal_bounds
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

    pub fn is_save_due(&self, now: Duration) -> bool {
        self.dirty && self.due_at.is_some_and(|due| now >= due)
    }

    /// Record new bounds and start the 500 millisecond save delay of B7.
    /// When preserving normal bounds on X11, bounds events only arm the delay.
    pub fn bounds_changed(&mut self, bounds: Rect, maximized: bool, now: Duration) {
        if self.preserve_normal_bounds {
            if maximized
                || self
                    .pending_initial_maximize_until
                    .is_some_and(|until| now >= until)
            {
                self.pending_initial_maximize_until = None;
            }
        } else {
            self.placement = placement_from_bounds(bounds, maximized);
        }
        self.dirty = true;
        self.due_at = Some(now.saturating_add(PLACEMENT_SAVE_DELAY));
    }

    /// Return the placement record when the save delay has ended.
    pub fn take_due_record(&mut self, now: Duration) -> Option<Placement> {
        self.take_due_record_live(now, None)
    }

    /// Settle from the live window state once the save delay ends and return the record to write.
    pub fn take_due_record_live(
        &mut self,
        now: Duration,
        live: Option<(Rect, WindowBoundsKind)>,
    ) -> Option<Placement> {
        if !self.is_save_due(now) {
            return None;
        }
        self.due_at = None;
        self.pending_initial_maximize_until = None;
        if self.preserve_normal_bounds
            && let Some((bounds, kind)) = live
        {
            self.settle_live(bounds, kind, Some(now));
        }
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
        let kind = if maximized {
            WindowBoundsKind::Maximized
        } else {
            WindowBoundsKind::Normal
        };
        self.close_record_live(bounds, kind, Duration::ZERO)
    }

    /// Settle the live state of a closing window and return the record to write at once.
    pub fn close_record_live(
        &mut self,
        bounds: Rect,
        kind: WindowBoundsKind,
        now: Duration,
    ) -> Placement {
        self.dirty = true;
        self.due_at = None;
        self.settle_live(bounds, kind, Some(now))
    }

    /// Return the pending record to write when the app quits. Spec 08 B7 and E15.
    pub fn flush_on_quit(&mut self) -> Option<Placement> {
        self.flush_on_quit_live(None, Duration::ZERO)
    }

    /// Settle from the live window state and return the pending record on quit. Spec 08 B7 and E15.
    pub fn flush_on_quit_live(
        &mut self,
        live: Option<(Rect, WindowBoundsKind)>,
        now: Duration,
    ) -> Option<Placement> {
        self.due_at = None;
        if !self.dirty {
            return None;
        }
        if self.preserve_normal_bounds
            && let Some((bounds, kind)) = live
        {
            self.settle_live(bounds, kind, Some(now));
        }
        Some(self.placement)
    }

    fn settle_live(
        &mut self,
        bounds: Rect,
        kind: WindowBoundsKind,
        now: Option<Duration>,
    ) -> Placement {
        if let (Some(until), Some(now)) = (self.pending_initial_maximize_until, now)
            && now >= until
        {
            self.pending_initial_maximize_until = None;
        }
        if !self.preserve_normal_bounds {
            self.placement = placement_from_bounds(bounds, kind == WindowBoundsKind::Maximized);
            return self.placement;
        }
        match kind {
            WindowBoundsKind::Normal => {
                if self.pending_initial_maximize_until.is_none() || bounds != self.placement.rect()
                {
                    self.pending_initial_maximize_until = None;
                    self.placement = placement_from_bounds(bounds, false);
                }
            }
            WindowBoundsKind::Maximized => {
                self.pending_initial_maximize_until = None;
                self.placement.maximized = true;
            }
            WindowBoundsKind::Fullscreen => {}
        }
        self.placement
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
#[path = "window_placement_tests.rs"]
mod tests;
