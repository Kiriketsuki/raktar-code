//! Pure state machine and placement rules for control hints. Spec 08 B65.

use std::fmt;
use std::time::Duration;

pub const HINT_HOVER_DELAY: Duration = Duration::from_millis(600);
pub const HINT_GAP_PX: f32 = 6.0;
pub const HINT_VIEWPORT_MARGIN_PX: f32 = 4.0;
pub const HINT_POINTER_MOVE_EPSILON_PX: f32 = 0.5;
const HALF_DIVISOR: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HintRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HintSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HintPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintTrigger {
    Pointer,
    Keyboard,
}

#[derive(Clone, PartialEq)]
pub struct HintTarget {
    pub id: String,
    pub text: String,
    pub anchor: HintRect,
}

impl fmt::Debug for HintTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print hint text because it can hold a user filename.
        formatter
            .debug_struct("HintTarget")
            .field("id", &self.id)
            .field("text_len", &self.text.len())
            .field("anchor", &self.anchor)
            .finish()
    }
}

#[derive(Clone, PartialEq)]
pub struct ActiveHint {
    pub id: String,
    pub text: String,
    pub anchor: HintRect,
    pub trigger: HintTrigger,
}

impl fmt::Debug for ActiveHint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print hint text because it can hold a user filename.
        formatter
            .debug_struct("ActiveHint")
            .field("id", &self.id)
            .field("text_len", &self.text.len())
            .field("anchor", &self.anchor)
            .field("trigger", &self.trigger)
            .finish()
    }
}

#[derive(Clone, PartialEq)]
struct PendingHover {
    id: String,
    text: String,
    anchor: HintRect,
    generation: u64,
    pointer: Option<HintPoint>,
}

impl fmt::Debug for PendingHover {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print hint text because it can hold a user filename.
        formatter
            .debug_struct("PendingHover")
            .field("id", &self.id)
            .field("text_len", &self.text.len())
            .field("anchor", &self.anchor)
            .field("generation", &self.generation)
            .field("pointer", &self.pointer)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerEffect {
    Keep,
    Cancel,
    Start { generation: u64, delay: Duration },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HintStep {
    pub changed: bool,
    pub timer: TimerEffect,
}

impl HintStep {
    const fn unchanged() -> Self {
        Self {
            changed: false,
            timer: TimerEffect::Keep,
        }
    }

    const fn changed(timer: TimerEffect) -> Self {
        Self {
            changed: true,
            timer,
        }
    }
}

/// Build the hint text from the screen reader name and an optional shortcut label.
pub fn sign_control_hint_text(screen_reader_name: &str, shortcut: Option<&str>) -> String {
    match shortcut.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => format!("{screen_reader_name} ({text})"),
        None => screen_reader_name.to_string(),
    }
}

/// Place a hint beside its control while keeping it inside the window viewport.
pub fn place_hint_rect(anchor: HintRect, hint: HintSize, viewport: HintSize) -> HintPoint {
    let margin = HINT_VIEWPORT_MARGIN_PX;
    let max_x = (viewport.width - hint.width - margin).max(0.0);
    let min_x = margin.min(max_x);
    let centered_x = anchor.x + (anchor.width - hint.width) / HALF_DIVISOR;
    let x = centered_x.clamp(min_x, max_x);

    let below_y = anchor.y + anchor.height + HINT_GAP_PX;
    let above_y = anchor.y - hint.height - HINT_GAP_PX;
    let max_y = (viewport.height - hint.height - margin).max(0.0);
    let min_y = margin.min(max_y);
    let y = if below_y + hint.height <= viewport.height - margin {
        below_y.max(min_y)
    } else if above_y >= margin {
        above_y
    } else {
        below_y.clamp(min_y, max_y)
    };
    HintPoint { x, y }
}

fn pointer_moved(previous: Option<HintPoint>, current: HintPoint) -> bool {
    match previous {
        Some(old) => {
            (old.x - current.x).abs() > HINT_POINTER_MOVE_EPSILON_PX
                || (old.y - current.y).abs() > HINT_POINTER_MOVE_EPSILON_PX
        }
        None => false,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ControlHintState {
    shown: Option<ActiveHint>,
    pending: Option<PendingHover>,
    hovered_id: Option<String>,
    focused_id: Option<String>,
    suppressed_hover_id: Option<String>,
    suppressed_focus_id: Option<String>,
    next_generation: u64,
}

impl ControlHintState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shown(&self) -> Option<&ActiveHint> {
        self.shown.as_ref()
    }

    pub fn has_pending_timer(&self) -> bool {
        self.pending.is_some()
    }

    pub fn on_pointer_enter(&mut self, target: HintTarget, pointer: Option<HintPoint>) -> HintStep {
        self.hovered_id = Some(target.id.clone());
        if self.suppressed_hover_id.as_deref() == Some(target.id.as_str()) {
            return HintStep::unchanged();
        }
        if let Some(active) = self.shown.as_mut()
            && active.id == target.id
            && active.trigger == HintTrigger::Pointer
        {
            let changed = active.text != target.text || active.anchor != target.anchor;
            active.text = target.text;
            active.anchor = target.anchor;
            return HintStep {
                changed,
                timer: TimerEffect::Keep,
            };
        }
        let had_other_shown = self.shown.take().is_some();
        let generation = self.bump_generation();
        self.pending = Some(PendingHover {
            id: target.id,
            text: target.text,
            anchor: target.anchor,
            generation,
            pointer,
        });
        HintStep {
            changed: had_other_shown,
            timer: TimerEffect::Start {
                generation,
                delay: HINT_HOVER_DELAY,
            },
        }
    }

    pub fn on_pointer_move(&mut self, pointer: HintPoint) -> HintStep {
        let Some(pending) = self.pending.as_mut() else {
            return HintStep::unchanged();
        };
        if !pointer_moved(pending.pointer, pointer) {
            if pending.pointer.is_none() {
                pending.pointer = Some(pointer);
            }
            return HintStep::unchanged();
        }
        let generation = self.next_generation.wrapping_add(1);
        self.next_generation = generation;
        pending.generation = generation;
        pending.pointer = Some(pointer);
        HintStep {
            changed: false,
            timer: TimerEffect::Start {
                generation,
                delay: HINT_HOVER_DELAY,
            },
        }
    }

    pub fn on_pointer_leave(&mut self, id: &str) -> HintStep {
        if self.hovered_id.as_deref() == Some(id) {
            self.hovered_id = None;
        }
        if self.suppressed_hover_id.as_deref() == Some(id) {
            self.suppressed_hover_id = None;
        }
        let cancelled = self.cancel_pending_matching(id);
        let cleared =
            self.clear_shown_if(|active| active.id == id && active.trigger == HintTrigger::Pointer);
        HintStep {
            changed: cleared,
            timer: if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            },
        }
    }

    pub fn on_timer_fired(&mut self, generation: u64) -> bool {
        let matches = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.generation == generation);
        if !matches {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        self.shown = Some(ActiveHint {
            id: pending.id,
            text: pending.text,
            anchor: pending.anchor,
            trigger: HintTrigger::Pointer,
        });
        true
    }

    pub fn on_keyboard_focus(&mut self, target: HintTarget) -> HintStep {
        if self.focused_id.as_deref() != Some(target.id.as_str()) {
            self.focused_id = Some(target.id.clone());
            self.suppressed_focus_id = None;
        }
        if self.suppressed_focus_id.as_deref() == Some(target.id.as_str()) {
            return HintStep::unchanged();
        }
        let cancelled = self.cancel_pending();
        let next = ActiveHint {
            id: target.id,
            text: target.text,
            anchor: target.anchor,
            trigger: HintTrigger::Keyboard,
        };
        let changed = self.shown.as_ref() != Some(&next);
        self.shown = Some(next);
        HintStep {
            changed,
            timer: if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            },
        }
    }

    pub fn on_pointer_focus(&mut self, id: &str) -> HintStep {
        self.focused_id = Some(id.to_string());
        self.suppressed_focus_id = Some(id.to_string());
        self.suppressed_hover_id = Some(id.to_string());
        let cancelled = self.cancel_pending_matching(id);
        let cleared = self.clear_shown_if(|active| active.id == id);
        HintStep {
            changed: cleared,
            timer: if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            },
        }
    }

    pub fn on_window_deactivated(&mut self) -> HintStep {
        self.suppressed_focus_id = self.focused_id.clone();
        self.hovered_id = None;
        self.suppressed_hover_id = None;
        let cancelled = self.cancel_pending();
        let cleared = self.shown.take().is_some();
        HintStep {
            changed: cleared,
            timer: if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            },
        }
    }

    pub fn on_focus_cleared(&mut self) -> HintStep {
        self.focused_id = None;
        self.suppressed_focus_id = None;
        let cleared = self.clear_shown_if(|active| active.trigger == HintTrigger::Keyboard);
        HintStep {
            changed: cleared,
            timer: TimerEffect::Keep,
        }
    }

    pub fn on_press(&mut self) -> HintStep {
        self.dismiss_and_suppress(true)
    }

    pub fn on_escape(&mut self) -> HintStep {
        self.dismiss_and_suppress(true)
    }

    pub fn on_scroll(&mut self) -> HintStep {
        self.dismiss_and_suppress(false)
    }

    pub fn reconcile_controls(&mut self, present: &[HintTarget]) -> HintStep {
        let mut changed = false;
        let mut cancelled = false;
        if let Some(active) = self.shown.as_mut() {
            match present.iter().find(|item| item.id == active.id) {
                Some(item) => {
                    if active.text != item.text || active.anchor != item.anchor {
                        active.text = item.text.clone();
                        active.anchor = item.anchor;
                        changed = true;
                    }
                }
                None => {
                    self.shown = None;
                    changed = true;
                }
            }
        }
        if let Some(pending) = self.pending.as_mut() {
            match present.iter().find(|item| item.id == pending.id) {
                Some(item) => {
                    pending.text = item.text.clone();
                    pending.anchor = item.anchor;
                }
                None => {
                    self.pending = None;
                    cancelled = true;
                }
            }
        }
        self.prune_missing_ids(present);
        HintStep {
            changed,
            timer: if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            },
        }
    }

    fn dismiss_and_suppress(&mut self, suppress_focus: bool) -> HintStep {
        if suppress_focus {
            self.suppressed_focus_id = self.focused_id.clone();
        }
        self.suppressed_hover_id = self.hovered_id.clone();
        let cancelled = self.cancel_pending();
        let cleared = self.shown.take().is_some();
        if cleared || cancelled {
            HintStep::changed(if cancelled {
                TimerEffect::Cancel
            } else {
                TimerEffect::Keep
            })
        } else {
            HintStep::unchanged()
        }
    }

    fn prune_missing_ids(&mut self, present: &[HintTarget]) {
        let has = |target: &Option<String>| {
            target
                .as_deref()
                .is_some_and(|id| present.iter().any(|item| item.id == id))
        };
        if !has(&self.hovered_id) {
            self.hovered_id = None;
        }
        if !has(&self.suppressed_hover_id) {
            self.suppressed_hover_id = None;
        }
        if !has(&self.focused_id) {
            self.focused_id = None;
        }
        if !has(&self.suppressed_focus_id) {
            self.suppressed_focus_id = None;
        }
    }

    fn bump_generation(&mut self) -> u64 {
        self.next_generation = self.next_generation.wrapping_add(1);
        self.next_generation
    }

    fn cancel_pending(&mut self) -> bool {
        self.pending.take().is_some()
    }

    fn cancel_pending_matching(&mut self, id: &str) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.id == id)
        {
            self.pending = None;
            true
        } else {
            false
        }
    }

    fn clear_shown_if(&mut self, predicate: impl Fn(&ActiveHint) -> bool) -> bool {
        if self.shown.as_ref().is_some_and(predicate) {
            self.shown = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, text: &str, x: f32, y: f32) -> HintTarget {
        HintTarget {
            id: id.to_string(),
            text: text.to_string(),
            anchor: HintRect {
                x,
                y,
                width: 36.0,
                height: 32.0,
            },
        }
    }

    #[test]
    fn b65_sign_control_hint_text_uses_screen_reader_name_and_optional_shortcut() {
        assert_eq!(
            sign_control_hint_text("Minimize window", None),
            "Minimize window"
        );
        assert_eq!(
            sign_control_hint_text("Hide sidebar", Some("Ctrl+B")),
            "Hide sidebar (Ctrl+B)"
        );
        assert_eq!(
            sign_control_hint_text("Close tab", Some("   ")),
            "Close tab"
        );
    }

    #[test]
    fn b65_hover_waits_for_600ms_rest_and_restarts_on_pointer_move() {
        let mut state = ControlHintState::new();
        let step = state.on_pointer_enter(
            target("sidebar-toggle", "Hide sidebar", 0.0, 0.0),
            Some(HintPoint { x: 10.0, y: 10.0 }),
        );
        let first_gen = match step.timer {
            TimerEffect::Start { generation, delay } => {
                assert_eq!(delay, HINT_HOVER_DELAY);
                generation
            }
            other => panic!("expected start timer, got {other:?}"),
        };
        assert!(state.shown().is_none());
        assert!(state.has_pending_timer());

        let moved = state.on_pointer_move(HintPoint { x: 16.0, y: 10.0 });
        let second_gen = match moved.timer {
            TimerEffect::Start { generation, delay } => {
                assert_eq!(delay, HINT_HOVER_DELAY);
                generation
            }
            other => panic!("expected restarted timer, got {other:?}"),
        };
        assert_ne!(first_gen, second_gen);
        assert!(!state.on_timer_fired(first_gen));
        assert!(state.shown().is_none());
        assert!(state.on_timer_fired(second_gen));
        assert!(!state.has_pending_timer());
        assert_eq!(
            state.shown().map(|hint| hint.text.as_str()),
            Some("Hide sidebar")
        );
    }

    #[test]
    fn b65_keyboard_focus_opens_immediately_and_pointer_press_opens_none() {
        let mut state = ControlHintState::new();
        let step = state.on_keyboard_focus(target("window-close", "Close window", 900.0, 0.0));
        assert!(step.changed);
        assert!(!state.has_pending_timer());
        assert_eq!(
            state.shown().map(|hint| (hint.id.as_str(), hint.trigger)),
            Some(("window-close", HintTrigger::Keyboard))
        );

        let cleared = state.on_focus_cleared();
        assert!(cleared.changed);
        assert!(state.shown().is_none());

        let pressed = state.on_pointer_focus("window-close");
        assert!(!pressed.changed);
        assert!(state.shown().is_none());
        assert!(!state.has_pending_timer());
    }

    #[test]
    fn b65_closes_on_escape_press_scroll_leave_and_control_removal() {
        let mut state = ControlHintState::new();
        let control = target("work-panel-toggle", "Show work panel", 700.0, 40.0);
        let _ = state.on_keyboard_focus(control.clone());
        assert!(state.shown().is_some());

        let esc = state.on_escape();
        assert!(esc.changed);
        assert!(state.shown().is_none());
        let repeat = state.on_keyboard_focus(control.clone());
        assert!(!repeat.changed);
        assert!(state.shown().is_none());

        let _ = state.on_focus_cleared();
        let initial_enter =
            state.on_pointer_enter(control.clone(), Some(HintPoint { x: 710.0, y: 50.0 }));
        if let TimerEffect::Start { generation, .. } = initial_enter.timer {
            assert!(state.on_timer_fired(generation));
        } else {
            panic!("expected hover timer before scroll");
        }
        assert!(state.shown().is_some());
        let scroll = state.on_scroll();
        assert!(scroll.changed);
        assert!(state.shown().is_none());

        let enter = state.on_pointer_enter(control.clone(), Some(HintPoint { x: 710.0, y: 50.0 }));
        assert_eq!(enter.timer, TimerEffect::Keep);
        let _ = state.on_pointer_leave("work-panel-toggle");
        let reenter =
            state.on_pointer_enter(control.clone(), Some(HintPoint { x: 710.0, y: 50.0 }));
        if let TimerEffect::Start { generation, .. } = reenter.timer {
            assert!(state.on_timer_fired(generation));
        } else {
            panic!("expected hover timer after leave and reenter");
        }
        assert!(state.shown().is_some());

        let removed = state.reconcile_controls(&[]);
        assert!(removed.changed);
        assert!(state.shown().is_none());
        assert!(!state.has_pending_timer());
    }

    #[test]
    fn b65_at_most_one_hint_shows_and_placement_stays_inside_viewport() {
        let mut state = ControlHintState::new();
        let first = target("a", "First", 10.0, 10.0);
        let second = target("b", "Second", 100.0, 10.0);
        let _ = state.on_keyboard_focus(first);
        let _ = state.on_keyboard_focus(second);
        assert_eq!(state.shown().map(|hint| hint.id.as_str()), Some("b"));

        let viewport = HintSize {
            width: 400.0,
            height: 360.0,
        };
        let hint_size = HintSize {
            width: 140.0,
            height: 28.0,
        };
        let right_edge = place_hint_rect(
            HintRect {
                x: 364.0,
                y: 0.0,
                width: 36.0,
                height: 36.0,
            },
            hint_size,
            viewport,
        );
        assert!(right_edge.x >= HINT_VIEWPORT_MARGIN_PX);
        assert!(right_edge.x + hint_size.width <= viewport.width - HINT_VIEWPORT_MARGIN_PX);
        assert!(right_edge.y >= 36.0 + HINT_GAP_PX);

        let bottom_edge = place_hint_rect(
            HintRect {
                x: 10.0,
                y: 330.0,
                width: 36.0,
                height: 28.0,
            },
            hint_size,
            viewport,
        );
        assert!(bottom_edge.y + hint_size.height <= 330.0 - HINT_GAP_PX + 0.01);
        assert!(bottom_edge.y >= HINT_VIEWPORT_MARGIN_PX);
    }

    #[test]
    fn g2_window_deactivation_clears_hint_and_timer_and_blocks_reopen() {
        let mut state = ControlHintState::new();
        let control = target("sidebar-toggle", "Hide sidebar", 10.0, 10.0);
        let _ = state.on_keyboard_focus(control.clone());
        assert!(state.shown().is_some());

        let step = state.on_window_deactivated();
        assert!(step.changed);
        assert!(state.shown().is_none());
        assert!(!state.has_pending_timer());

        let repeat = state.on_keyboard_focus(control.clone());
        assert!(!repeat.changed);
        assert!(state.shown().is_none());

        let enter = state.on_pointer_enter(control, Some(HintPoint { x: 12.0, y: 12.0 }));
        assert!(matches!(enter.timer, TimerEffect::Start { .. }));
        let cancelled = state.on_window_deactivated();
        assert_eq!(cancelled.timer, TimerEffect::Cancel);
        assert!(!state.has_pending_timer());
    }

    #[test]
    fn g3_pointer_focus_affects_only_focused_control() {
        let mut state = ControlHintState::new();
        let other = target("work-panel-toggle", "Show work panel", 700.0, 10.0);
        let enter = state.on_pointer_enter(other, Some(HintPoint { x: 710.0, y: 20.0 }));
        assert!(matches!(enter.timer, TimerEffect::Start { .. }));

        let focus = state.on_pointer_focus("sidebar-toggle");
        assert!(!focus.changed);
        assert_eq!(focus.timer, TimerEffect::Keep);
        assert!(state.has_pending_timer());
        if let TimerEffect::Start { generation, .. } = enter.timer {
            assert!(state.on_timer_fired(generation));
        }
        assert_eq!(
            state.shown().map(|hint| hint.id.as_str()),
            Some("work-panel-toggle")
        );
    }

    #[test]
    fn g10_debug_output_redacts_hint_text() {
        let secret = "Close secret-client-file.rs";
        let item = target("tab-close-0", secret, 10.0, 10.0);
        assert!(!format!("{item:?}").contains(secret));
        let mut state = ControlHintState::new();
        let _ = state.on_keyboard_focus(item.clone());
        assert!(!format!("{state:?}").contains(secret));
        let _ = state.on_pointer_enter(item, Some(HintPoint { x: 12.0, y: 12.0 }));
        assert!(!format!("{state:?}").contains(secret));
    }
}
