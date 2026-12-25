//! Pure scroll key rule of spec 08 B67 and 11 B75.

use crate::composer_model::KeyModifiers;
use crate::theme::SCROLL_KEY_LINE_HEIGHT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollFocus {
    Part,
    SingleLineTextField,
    MultiLineTextField,
    OpenList,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollKeyStep {
    Move(f32),
    Start,
    End,
}

pub fn scroll_key_step(
    key: &str,
    part_height: f32,
    focus: ScrollFocus,
    modifiers: KeyModifiers,
) -> Option<ScrollKeyStep> {
    if modifiers.any() {
        return None;
    }
    if !part_height.is_finite() || part_height <= 0.0 {
        return None;
    }
    let line = SCROLL_KEY_LINE_HEIGHT;
    let page = part_height - line;
    match focus {
        ScrollFocus::Part => match key {
            "up" => Some(ScrollKeyStep::Move(-line)),
            "down" => Some(ScrollKeyStep::Move(line)),
            "pageup" if page > 0.0 => Some(ScrollKeyStep::Move(-page)),
            "pagedown" if page > 0.0 => Some(ScrollKeyStep::Move(page)),
            "home" => Some(ScrollKeyStep::Start),
            "end" => Some(ScrollKeyStep::End),
            _ => None,
        },
        ScrollFocus::SingleLineTextField => match key {
            "pageup" if page > 0.0 => Some(ScrollKeyStep::Move(-page)),
            "pagedown" if page > 0.0 => Some(ScrollKeyStep::Move(page)),
            _ => None,
        },
        ScrollFocus::MultiLineTextField | ScrollFocus::OpenList | ScrollFocus::Outside => None,
    }
}

pub const SCROLL_HOLD_ACCEL_DELAY_MS: u64 = 400;
pub const SCROLL_HOLD_RAMP_MS: u64 = 800;
pub const SCROLL_HOLD_MAX_MULTIPLIER: f32 = 3.0;
pub const SCROLL_HOLD_RESET_GAP_MS: u64 = 350;

const SCROLL_HOLD_BASE_MULTIPLIER: f32 = 1.0;
const SCROLL_HOLD_MIN_PROGRESS: f32 = 0.0;
const SCROLL_HOLD_MAX_PROGRESS: f32 = 1.0;

pub fn part_scroll_key_step(
    key: &str,
    part_height: f32,
    focus: ScrollFocus,
    modifiers: KeyModifiers,
) -> Option<ScrollKeyStep> {
    match focus {
        ScrollFocus::Part => scroll_key_step(key, part_height, focus, modifiers),
        ScrollFocus::SingleLineTextField
        | ScrollFocus::MultiLineTextField
        | ScrollFocus::OpenList
        | ScrollFocus::Outside => None,
    }
}

pub fn hold_speed_multiplier(held_ms: u64) -> f32 {
    if held_ms < SCROLL_HOLD_ACCEL_DELAY_MS {
        return SCROLL_HOLD_BASE_MULTIPLIER;
    }
    let ramp_elapsed = held_ms
        .saturating_sub(SCROLL_HOLD_ACCEL_DELAY_MS)
        .min(SCROLL_HOLD_RAMP_MS);
    let progress = (ramp_elapsed as f32 / SCROLL_HOLD_RAMP_MS as f32)
        .clamp(SCROLL_HOLD_MIN_PROGRESS, SCROLL_HOLD_MAX_PROGRESS);
    SCROLL_HOLD_BASE_MULTIPLIER
        + progress * (SCROLL_HOLD_MAX_MULTIPLIER - SCROLL_HOLD_BASE_MULTIPLIER)
}

pub fn scale_scroll_step(step: ScrollKeyStep, multiplier: f32) -> ScrollKeyStep {
    match step {
        ScrollKeyStep::Move(delta) if multiplier.is_finite() && multiplier > 0.0 => {
            let scaled = delta * multiplier;
            if scaled.is_finite() {
                ScrollKeyStep::Move(scaled)
            } else {
                step
            }
        }
        ScrollKeyStep::Move(_) | ScrollKeyStep::Start | ScrollKeyStep::End => step,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScrollHoldState {
    active_key: Option<String>,
    start_ms: u64,
    last_ms: u64,
}

impl ScrollHoldState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.active_key = None;
        self.start_ms = 0;
        self.last_ms = 0;
    }

    pub fn multiplier(&mut self, key: &str, is_held: bool, now_ms: u64) -> f32 {
        if is_held {
            let same_key = self.active_key.as_deref() == Some(key);
            let in_window = now_ms >= self.last_ms
                && now_ms.saturating_sub(self.last_ms) <= SCROLL_HOLD_RESET_GAP_MS;
            if same_key && in_window {
                self.last_ms = now_ms;
                return hold_speed_multiplier(now_ms.saturating_sub(self.start_ms));
            }
        }
        self.active_key = Some(key.to_string());
        self.start_ms = now_ms;
        self.last_ms = now_ms;
        SCROLL_HOLD_BASE_MULTIPLIER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b67_scroll_keys_respect_focus_modifiers_and_bad_values() {
        let (height, focus) = (300.0, ScrollFocus::Part);
        let step = |key: &str| scroll_key_step(key, height, focus, KeyModifiers::default());
        let page = height - SCROLL_KEY_LINE_HEIGHT;
        assert_eq!(
            step("up"),
            Some(ScrollKeyStep::Move(-SCROLL_KEY_LINE_HEIGHT))
        );
        assert_eq!(
            step("down"),
            Some(ScrollKeyStep::Move(SCROLL_KEY_LINE_HEIGHT))
        );
        assert_eq!(step("pageup"), Some(ScrollKeyStep::Move(-page)));
        assert_eq!(step("pagedown"), Some(ScrollKeyStep::Move(page)));
        assert_eq!(step("home"), Some(ScrollKeyStep::Start));
        assert_eq!(step("end"), Some(ScrollKeyStep::End));
        let shift = KeyModifiers {
            shift: true,
            ..KeyModifiers::default()
        };
        assert_eq!(
            scroll_key_step("pagedown", 300.0, ScrollFocus::Part, shift),
            None
        );
        for focus in [
            ScrollFocus::MultiLineTextField,
            ScrollFocus::OpenList,
            ScrollFocus::Outside,
        ] {
            for key in ["up", "down", "pageup", "pagedown", "home", "end"] {
                let modifiers = KeyModifiers::default();
                assert_eq!(scroll_key_step(key, height, focus, modifiers), None);
            }
        }
        for key in ["left", "right", "enter", "a", "tab", ""] {
            assert_eq!(step(key), None);
        }
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, SCROLL_KEY_LINE_HEIGHT] {
            let modifiers = KeyModifiers::default();
            assert_eq!(scroll_key_step("pagedown", bad, focus, modifiers), None);
        }
    }

    #[test]
    fn b67_single_line_text_field_allows_only_page_keys() {
        let height = 300.0;
        let focus = ScrollFocus::SingleLineTextField;
        let page = height - SCROLL_KEY_LINE_HEIGHT;
        let none = KeyModifiers::default();
        assert_eq!(
            scroll_key_step("pageup", height, focus, none),
            Some(ScrollKeyStep::Move(-page))
        );
        assert_eq!(
            scroll_key_step("pagedown", height, focus, none),
            Some(ScrollKeyStep::Move(page))
        );
        for key in ["up", "down", "home", "end", "left", "right"] {
            assert_eq!(scroll_key_step(key, height, focus, none), None);
        }
        let shift = KeyModifiers {
            shift: true,
            ..KeyModifiers::default()
        };
        assert_eq!(scroll_key_step("pagedown", height, focus, shift), None);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, SCROLL_KEY_LINE_HEIGHT] {
            assert_eq!(scroll_key_step("pagedown", bad, focus, none), None);
        }
    }

    #[test]
    fn b67_part_scroll_key_step_handles_part_keys_and_guards() {
        let height = 300.0;
        let none = KeyModifiers::default();
        let page = height - SCROLL_KEY_LINE_HEIGHT;
        let step = |key: &str| part_scroll_key_step(key, height, ScrollFocus::Part, none);
        assert_eq!(
            step("up"),
            Some(ScrollKeyStep::Move(-SCROLL_KEY_LINE_HEIGHT))
        );
        assert_eq!(
            step("down"),
            Some(ScrollKeyStep::Move(SCROLL_KEY_LINE_HEIGHT))
        );
        assert_eq!(step("pageup"), Some(ScrollKeyStep::Move(-page)));
        assert_eq!(step("pagedown"), Some(ScrollKeyStep::Move(page)));
        assert_eq!(step("home"), Some(ScrollKeyStep::Start));
        assert_eq!(step("end"), Some(ScrollKeyStep::End));
        for key in ["left", "right", "enter", "a", "tab", ""] {
            assert_eq!(step(key), None);
        }
        let shift = KeyModifiers {
            shift: true,
            ..KeyModifiers::default()
        };
        assert_eq!(
            part_scroll_key_step("pagedown", height, ScrollFocus::Part, shift),
            None
        );
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, SCROLL_KEY_LINE_HEIGHT] {
            assert_eq!(
                part_scroll_key_step("pagedown", bad, ScrollFocus::Part, none),
                None
            );
        }
    }

    #[test]
    fn b67_part_scroll_key_step_rejects_text_fields_and_other_focus() {
        let height = 300.0;
        let none = KeyModifiers::default();
        for focus in [
            ScrollFocus::SingleLineTextField,
            ScrollFocus::MultiLineTextField,
            ScrollFocus::OpenList,
            ScrollFocus::Outside,
        ] {
            for key in ["up", "down", "pageup", "pagedown", "home", "end"] {
                assert_eq!(part_scroll_key_step(key, height, focus, none), None);
            }
        }
    }

    #[test]
    fn b75_hold_speed_multiplier_delays_ramps_and_caps() {
        assert_eq!(hold_speed_multiplier(0), 1.0);
        assert_eq!(hold_speed_multiplier(SCROLL_HOLD_ACCEL_DELAY_MS - 1), 1.0);
        assert_eq!(hold_speed_multiplier(SCROLL_HOLD_ACCEL_DELAY_MS), 1.0);
        let mid_time = SCROLL_HOLD_ACCEL_DELAY_MS + SCROLL_HOLD_RAMP_MS / 2;
        let mid = hold_speed_multiplier(mid_time);
        assert!((mid - 2.0).abs() < f32::EPSILON);
        let full_time = SCROLL_HOLD_ACCEL_DELAY_MS + SCROLL_HOLD_RAMP_MS;
        assert_eq!(hold_speed_multiplier(full_time), SCROLL_HOLD_MAX_MULTIPLIER);
        assert_eq!(
            hold_speed_multiplier(full_time + 5_000),
            SCROLL_HOLD_MAX_MULTIPLIER
        );
        assert_eq!(hold_speed_multiplier(u64::MAX), SCROLL_HOLD_MAX_MULTIPLIER);
    }

    #[test]
    fn b75_hold_state_accelerates_and_resets_cleanly() {
        let mut hold = ScrollHoldState::new();
        assert_eq!(hold.multiplier("pagedown", false, 1_000), 1.0);
        assert_eq!(hold.multiplier("pagedown", true, 1_200), 1.0);
        let mid_time = 1_000 + SCROLL_HOLD_ACCEL_DELAY_MS + SCROLL_HOLD_RAMP_MS / 2;
        assert_eq!(
            hold.multiplier("pagedown", true, 1_500),
            hold_speed_multiplier(500)
        );
        assert_eq!(
            hold.multiplier("pagedown", true, mid_time),
            hold_speed_multiplier(mid_time - 1_000)
        );
        let after_exact_gap = mid_time + SCROLL_HOLD_RESET_GAP_MS;
        assert_eq!(
            hold.multiplier("pagedown", true, after_exact_gap),
            hold_speed_multiplier(after_exact_gap - 1_000)
        );
        assert_eq!(hold.multiplier("pageup", true, after_exact_gap + 100), 1.0);
    }

    #[test]
    fn b75_hold_state_resets_on_release_gap_backwards_time_and_explicit_reset() {
        let mut hold = ScrollHoldState::new();
        assert_eq!(hold.multiplier("pagedown", false, 1_000), 1.0);
        assert_eq!(hold.multiplier("pagedown", true, 1_300), 1.0);
        assert_eq!(
            hold.multiplier("pagedown", true, 1_600),
            hold_speed_multiplier(600)
        );
        assert_eq!(hold.multiplier("pagedown", false, 1_700), 1.0);
        assert_eq!(hold.multiplier("pagedown", true, 2_000), 1.0);
        assert_eq!(
            hold.multiplier("pagedown", true, 2_000 + SCROLL_HOLD_RESET_GAP_MS + 1),
            1.0
        );
        assert_eq!(hold.multiplier("pagedown", true, 1_500), 1.0);
        hold.reset();
        assert_eq!(hold.multiplier("pagedown", true, 1_600), 1.0);
    }

    #[test]
    fn b75_scale_scroll_step_scales_move_and_ignores_invalid_values() {
        assert_eq!(
            scale_scroll_step(ScrollKeyStep::Move(100.0), 2.5),
            ScrollKeyStep::Move(250.0)
        );
        assert_eq!(
            scale_scroll_step(ScrollKeyStep::Move(-80.0), 1.5),
            ScrollKeyStep::Move(-120.0)
        );
        assert_eq!(
            scale_scroll_step(ScrollKeyStep::Start, 3.0),
            ScrollKeyStep::Start
        );
        assert_eq!(
            scale_scroll_step(ScrollKeyStep::End, 3.0),
            ScrollKeyStep::End
        );
        let base = ScrollKeyStep::Move(100.0);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(scale_scroll_step(base, bad), base);
        }
        assert_eq!(
            scale_scroll_step(ScrollKeyStep::Move(f32::MAX), 2.0),
            ScrollKeyStep::Move(f32::MAX)
        );
    }
}
