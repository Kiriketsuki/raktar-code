//! Pure rules for focus origin, control look, contrast and focus recovery. Spec 08 B60 to B64, B73.

pub const MIN_FOCUS_MARK_CONTRAST: f64 = 3.0;
const SRGB_LINEAR_THRESHOLD: f64 = 0.03928;
const SRGB_LINEAR_DIVISOR: f64 = 12.92;
const SRGB_GAMMA_OFFSET: f64 = 0.055;
const SRGB_GAMMA_DIVISOR: f64 = 1.055;
const SRGB_GAMMA_EXPONENT: f64 = 2.4;
const LUMINANCE_RED_WEIGHT: f64 = 0.2126;
const LUMINANCE_GREEN_WEIGHT: f64 = 0.7152;
const LUMINANCE_BLUE_WEIGHT: f64 = 0.0722;
const CONTRAST_OFFSET: f64 = 0.05;
const CHANNEL_MAX: f64 = 255.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusOrigin {
    #[default]
    Pointer,
    Keyboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusInputKind {
    Key,
    PointerPress,
    PointerMove,
}

/// Tracks the origin of the current focus step.
/// The origin locks when focus moves to a control and stays until focus moves again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FocusOriginState {
    last_input: FocusOrigin,
    focus_origin: FocusOrigin,
    focused_id: Option<u64>,
}

impl FocusOriginState {
    pub const fn new() -> Self {
        Self {
            last_input: FocusOrigin::Pointer,
            focus_origin: FocusOrigin::Pointer,
            focused_id: None,
        }
    }

    pub const fn origin(self) -> FocusOrigin {
        self.focus_origin
    }

    pub const fn last_input(self) -> FocusOrigin {
        self.last_input
    }

    pub const fn on_input(self, input: FocusInputKind) -> Self {
        let last_input = match input {
            FocusInputKind::Key => FocusOrigin::Keyboard,
            FocusInputKind::PointerPress => FocusOrigin::Pointer,
            FocusInputKind::PointerMove => self.last_input,
        };
        Self { last_input, ..self }
    }

    pub const fn on_press_on_focused(self) -> Self {
        match self.focused_id {
            Some(_) => Self {
                last_input: FocusOrigin::Pointer,
                focus_origin: FocusOrigin::Pointer,
                focused_id: self.focused_id,
            },
            None => Self {
                last_input: FocusOrigin::Pointer,
                ..self
            },
        }
    }

    pub const fn on_focus_change(self, focused_id: Option<u64>) -> Self {
        let unchanged = match (self.focused_id, focused_id) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if unchanged {
            return self;
        }
        let focus_origin = match focused_id {
            Some(_) => self.last_input,
            None => FocusOrigin::Pointer,
        };
        Self {
            last_input: self.last_input,
            focus_origin,
            focused_id,
        }
    }

    pub const fn on_keyboard_step(self, focused_id: Option<u64>) -> Self {
        let focus_origin = match focused_id {
            Some(_) => FocusOrigin::Keyboard,
            None => FocusOrigin::Pointer,
        };
        Self {
            last_input: FocusOrigin::Keyboard,
            focus_origin,
            focused_id,
        }
    }
}

/// Pure rule for returning focus when a check control is temporarily disabled in place (B73).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PendingFocusReturn {
    lost_id: Option<u64>,
    origin: FocusOrigin,
}

impl PendingFocusReturn {
    pub const fn new() -> Self {
        Self {
            lost_id: None,
            origin: FocusOrigin::Pointer,
        }
    }

    pub const fn record_loss(self, control_id: u64, origin: FocusOrigin) -> Self {
        Self {
            lost_id: Some(control_id),
            origin,
        }
    }

    pub const fn on_user_move(self) -> Self {
        Self {
            lost_id: None,
            origin: FocusOrigin::Pointer,
        }
    }

    pub const fn pending_id(self) -> Option<u64> {
        self.lost_id
    }

    pub const fn take_if_returned(
        self,
        returned_available: bool,
    ) -> (Self, Option<(u64, FocusOrigin)>) {
        match self.lost_id {
            Some(id) if returned_available => (Self::new(), Some((id, self.origin))),
            _ => (self, None),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Button,
    HiddenButton,
    Row,
    Link,
    TextField,
    ComposerField,
    ScrollBox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCursor {
    Pointer,
    Text,
    Default,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlLookPlan {
    pub focus_mark: bool,
    pub hover_fill: bool,
    pub cursor: ControlCursor,
    pub disabled_dim: bool,
}

pub const fn shows_focus_mark(kind: ControlKind, origin: FocusOrigin) -> bool {
    match kind {
        ControlKind::Button
        | ControlKind::HiddenButton
        | ControlKind::Row
        | ControlKind::Link
        | ControlKind::ScrollBox => {
            matches!(origin, FocusOrigin::Keyboard)
        }
        ControlKind::TextField => true,
        ControlKind::ComposerField => false,
    }
}

pub const fn control_cursor(kind: ControlKind, enabled: bool) -> ControlCursor {
    if !enabled {
        return ControlCursor::Default;
    }
    match kind {
        ControlKind::Button | ControlKind::Row | ControlKind::Link => ControlCursor::Pointer,
        ControlKind::TextField | ControlKind::ComposerField => ControlCursor::Text,
        ControlKind::HiddenButton | ControlKind::ScrollBox => ControlCursor::Default,
    }
}

pub const fn control_look_plan(
    kind: ControlKind,
    origin: FocusOrigin,
    enabled: bool,
) -> ControlLookPlan {
    if !enabled {
        return ControlLookPlan {
            focus_mark: false,
            hover_fill: false,
            cursor: ControlCursor::Default,
            disabled_dim: true,
        };
    }
    let hover_fill = matches!(
        kind,
        ControlKind::Button | ControlKind::Row | ControlKind::Link
    );
    ControlLookPlan {
        focus_mark: shows_focus_mark(kind, origin),
        hover_fill,
        cursor: control_cursor(kind, true),
        disabled_dim: false,
    }
}

pub fn next_focus_index(current: Option<usize>, len: usize, backwards: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let next = match current {
        Some(index) if backwards => (index + len - 1) % len,
        Some(index) => (index + 1) % len,
        None if backwards => len - 1,
        None => 0,
    };
    Some(next)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusArea {
    #[default]
    Other,
    TopBar,
    SidebarRow {
        index: usize,
        list_index: usize,
    },
    SidebarControl,
    SidebarFooterControl,
    Timeline,
    Composer,
    WorkPanel,
    SettingsDialog,
    SettingsScreen,
    AddStepDialog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecoveryAvailability {
    pub sidebar_rows: usize,
    pub has_composer: bool,
    pub has_work_panel: bool,
    pub settings_dialog_open: bool,
    pub settings_open: bool,
    pub add_step_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryTarget {
    Composer,
    SidebarRow(usize),
    SidebarFallback,
    SidebarFooterFallback,
    WorkPanelFallback,
    TopBarFallback,
    SettingsDialogFallback,
    SettingsScreenFallback,
    AddStepFallback,
    AreaOrRoot,
}

pub const fn nearest_row_index(previous: usize, remaining: usize) -> Option<usize> {
    if remaining == 0 {
        return None;
    }
    if previous < remaining {
        Some(previous)
    } else {
        Some(remaining - 1)
    }
}

/// Pick the nearest interactive row currently in view, without scrolling (B73).
pub fn nearest_visible_row_index(
    previous_list_index: usize,
    visible_start: usize,
    visible_end: usize,
    interactive_list_indices: &[usize],
) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (row_index, &list_index) in interactive_list_indices.iter().enumerate() {
        if list_index < visible_start || list_index >= visible_end {
            continue;
        }
        let distance = list_index.abs_diff(previous_list_index);
        let better = match best {
            None => true,
            Some((_, best_dist)) => distance < best_dist,
        };
        if better {
            best = Some((row_index, distance));
        }
    }
    best.map(|(row_index, _)| row_index)
}

pub const fn focus_recovery_target(
    area: FocusArea,
    availability: RecoveryAvailability,
) -> RecoveryTarget {
    if availability.settings_dialog_open {
        return RecoveryTarget::SettingsDialogFallback;
    }
    if availability.settings_open {
        return RecoveryTarget::SettingsScreenFallback;
    }
    if availability.add_step_open {
        return RecoveryTarget::AddStepFallback;
    }
    match area {
        FocusArea::Timeline | FocusArea::Composer => {
            if availability.has_composer {
                RecoveryTarget::Composer
            } else {
                RecoveryTarget::AreaOrRoot
            }
        }
        FocusArea::SidebarRow { index, .. } => {
            match nearest_row_index(index, availability.sidebar_rows) {
                Some(target) => RecoveryTarget::SidebarRow(target),
                None => RecoveryTarget::SidebarFallback,
            }
        }
        FocusArea::SidebarControl => RecoveryTarget::SidebarFallback,
        FocusArea::SidebarFooterControl => RecoveryTarget::SidebarFooterFallback,
        FocusArea::WorkPanel => {
            if availability.has_work_panel {
                RecoveryTarget::WorkPanelFallback
            } else if availability.has_composer {
                RecoveryTarget::Composer
            } else {
                RecoveryTarget::AreaOrRoot
            }
        }
        FocusArea::TopBar => RecoveryTarget::TopBarFallback,
        FocusArea::SettingsDialog => RecoveryTarget::SettingsDialogFallback,
        FocusArea::SettingsScreen => RecoveryTarget::SettingsScreenFallback,
        FocusArea::AddStepDialog => RecoveryTarget::AddStepFallback,
        FocusArea::Other => RecoveryTarget::AreaOrRoot,
    }
}

pub fn relative_luminance(rgb: u32) -> f64 {
    let red = linear_channel(((rgb >> 16) & 0xFF) as f64 / CHANNEL_MAX);
    let green = linear_channel(((rgb >> 8) & 0xFF) as f64 / CHANNEL_MAX);
    let blue = linear_channel((rgb & 0xFF) as f64 / CHANNEL_MAX);
    LUMINANCE_RED_WEIGHT * red + LUMINANCE_GREEN_WEIGHT * green + LUMINANCE_BLUE_WEIGHT * blue
}

pub fn contrast_ratio(first: u32, second: u32) -> f64 {
    let first_lum = relative_luminance(first);
    let second_lum = relative_luminance(second);
    let (light, dark) = if first_lum >= second_lum {
        (first_lum, second_lum)
    } else {
        (second_lum, first_lum)
    };
    (light + CONTRAST_OFFSET) / (dark + CONTRAST_OFFSET)
}

fn linear_channel(channel: f64) -> f64 {
    if channel <= SRGB_LINEAR_THRESHOLD {
        channel / SRGB_LINEAR_DIVISOR
    } else {
        ((channel + SRGB_GAMMA_OFFSET) / SRGB_GAMMA_DIVISOR).powf(SRGB_GAMMA_EXPONENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK_PALETTE, LIGHT_PALETTE, control_backgrounds};

    #[test]
    fn b61_k1_focus_origin_locks_on_focus_step_not_raw_key_or_free_press() {
        // Click button 1 -> origin is Pointer. Press Shift or shortcut (focus stays on 1) -> stays Pointer.
        let state = FocusOriginState::new()
            .on_input(FocusInputKind::PointerPress)
            .on_focus_change(Some(1));
        assert_eq!(state.origin(), FocusOrigin::Pointer);
        let after_key_same_focus = state.on_input(FocusInputKind::Key).on_focus_change(Some(1));
        assert_eq!(after_key_same_focus.origin(), FocusOrigin::Pointer);

        // Move focus by Tab to button 2 -> origin is Keyboard.
        let after_tab = after_key_same_focus
            .on_input(FocusInputKind::Key)
            .on_focus_change(Some(2));
        assert_eq!(after_tab.origin(), FocusOrigin::Keyboard);

        // Click a free place that takes no focus (focus stays on 2) -> stays Keyboard.
        let after_free_press = after_tab
            .on_input(FocusInputKind::PointerPress)
            .on_focus_change(Some(2));
        assert_eq!(after_free_press.origin(), FocusOrigin::Keyboard);

        // App moves focus after Enter (last input Key) to composer 3 -> Keyboard.
        let after_enter_move = after_free_press
            .on_input(FocusInputKind::Key)
            .on_focus_change(Some(3));
        assert_eq!(after_enter_move.origin(), FocusOrigin::Keyboard);

        // Pointer move never alters last_input or focus_origin.
        let after_move = after_enter_move.on_input(FocusInputKind::PointerMove);
        assert_eq!(after_move.origin(), FocusOrigin::Keyboard);
        assert_eq!(after_move.last_input(), FocusOrigin::Keyboard);

        // R1: pointer press ON the focused control hides the mark even without handle change.
        let after_same_press = after_move.on_press_on_focused();
        assert_eq!(after_same_press.origin(), FocusOrigin::Pointer);
        assert_eq!(after_same_press.last_input(), FocusOrigin::Pointer);
    }

    #[test]
    fn b73_k3_pending_focus_return_restores_same_control_unless_user_moves() {
        let pending = PendingFocusReturn::new().record_loss(42, FocusOrigin::Keyboard);
        let (still_pending, none) = pending.take_if_returned(false);
        assert_eq!(none, None);
        assert_eq!(still_pending.pending_id(), Some(42));
        let (cleared, restored) = still_pending.take_if_returned(true);
        assert_eq!(restored, Some((42, FocusOrigin::Keyboard)));
        assert_eq!(cleared.pending_id(), None);

        let moved = PendingFocusReturn::new()
            .record_loss(42, FocusOrigin::Keyboard)
            .on_user_move();
        let (_, skipped) = moved.take_if_returned(true);
        assert_eq!(skipped, None);
    }

    #[test]
    fn b73_r4_nearest_visible_row_picks_in_view_without_scroll() {
        let indices = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(nearest_visible_row_index(1, 5, 9, &indices), Some(5));
        assert_eq!(nearest_visible_row_index(9, 2, 6, &indices), Some(5));
        assert_eq!(nearest_visible_row_index(4, 2, 6, &indices), Some(4));
        assert_eq!(nearest_visible_row_index(4, 5, 5, &indices), None);
    }

    #[test]
    fn b61_b63_b64_control_look_plan_follows_kind_origin_and_enabled_state() {
        let key_button = control_look_plan(ControlKind::Button, FocusOrigin::Keyboard, true);
        assert!(key_button.focus_mark && key_button.hover_fill && !key_button.disabled_dim);
        assert_eq!(key_button.cursor, ControlCursor::Pointer);

        let press_button = control_look_plan(ControlKind::Button, FocusOrigin::Pointer, true);
        assert!(!press_button.focus_mark && press_button.hover_fill);

        let press_row = control_look_plan(ControlKind::Row, FocusOrigin::Pointer, true);
        assert!(!press_row.focus_mark && press_row.hover_fill);
        assert_eq!(press_row.cursor, ControlCursor::Pointer);

        let press_field = control_look_plan(ControlKind::TextField, FocusOrigin::Pointer, true);
        assert!(press_field.focus_mark && !press_field.hover_fill);
        assert_eq!(press_field.cursor, ControlCursor::Text);

        let key_composer =
            control_look_plan(ControlKind::ComposerField, FocusOrigin::Keyboard, true);
        assert!(!key_composer.focus_mark && !key_composer.hover_fill);
        assert_eq!(key_composer.cursor, ControlCursor::Text);

        let disabled = control_look_plan(ControlKind::Button, FocusOrigin::Keyboard, false);
        assert!(!disabled.focus_mark && !disabled.hover_fill && disabled.disabled_dim);
        assert_eq!(disabled.cursor, ControlCursor::Default);
    }

    #[test]
    fn b62_a33_focus_mark_contrast_is_at_least_3_to_1_on_every_background_in_both_palettes() {
        for (name, palette) in [("light", LIGHT_PALETTE), ("dark", DARK_PALETTE)] {
            for background in control_backgrounds(palette) {
                let ratio = contrast_ratio(palette.focus_mark, background);
                assert!(
                    ratio >= MIN_FOCUS_MARK_CONTRAST,
                    "{name} focus_mark {:#08X} on {background:#08X} had contrast {ratio:.2}",
                    palette.focus_mark,
                );
            }
        }
    }

    #[test]
    fn b60_next_focus_index_wraps_forward_and_backward() {
        assert_eq!(next_focus_index(None, 0, false), None);
        assert_eq!(next_focus_index(None, 3, false), Some(0));
        assert_eq!(next_focus_index(None, 3, true), Some(2));
        assert_eq!(next_focus_index(Some(2), 3, false), Some(0));
        assert_eq!(next_focus_index(Some(0), 3, true), Some(2));
        assert_eq!(next_focus_index(Some(1), 3, false), Some(2));
    }

    #[test]
    fn b73_a33_k3_focus_recovery_keeps_modals_and_chooses_area_targets() {
        let ready = RecoveryAvailability {
            sidebar_rows: 3,
            has_composer: true,
            has_work_panel: true,
            settings_dialog_open: false,
            settings_open: false,
            add_step_open: false,
        };
        assert_eq!(
            focus_recovery_target(FocusArea::Timeline, ready),
            RecoveryTarget::Composer
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::SidebarRow {
                    index: 1,
                    list_index: 1,
                },
                ready
            ),
            RecoveryTarget::SidebarRow(1)
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::SidebarRow {
                    index: 5,
                    list_index: 5,
                },
                ready
            ),
            RecoveryTarget::SidebarRow(2)
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::Other,
                RecoveryAvailability {
                    settings_open: true,
                    ..ready
                }
            ),
            RecoveryTarget::SettingsScreenFallback
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::Other,
                RecoveryAvailability {
                    settings_open: true,
                    settings_dialog_open: true,
                    ..ready
                }
            ),
            RecoveryTarget::SettingsDialogFallback
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::Other,
                RecoveryAvailability {
                    add_step_open: true,
                    ..ready
                }
            ),
            RecoveryTarget::AddStepFallback
        );
    }
}
