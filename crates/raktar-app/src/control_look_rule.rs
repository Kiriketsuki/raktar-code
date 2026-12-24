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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FocusOriginState {
    origin: FocusOrigin,
}

impl FocusOriginState {
    pub const fn new() -> Self {
        Self {
            origin: FocusOrigin::Pointer,
        }
    }

    pub const fn origin(self) -> FocusOrigin {
        self.origin
    }

    pub const fn on_input(self, input: FocusInputKind) -> Self {
        match input {
            FocusInputKind::Key => Self {
                origin: FocusOrigin::Keyboard,
            },
            FocusInputKind::PointerPress => Self {
                origin: FocusOrigin::Pointer,
            },
            FocusInputKind::PointerMove => self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Button,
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
        ControlKind::Button | ControlKind::Row | ControlKind::Link | ControlKind::ScrollBox => {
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
        ControlKind::ScrollBox => ControlCursor::Default,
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
    },
    SidebarControl,
    Timeline,
    Composer,
    WorkPanel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecoveryAvailability {
    pub sidebar_rows: usize,
    pub has_composer: bool,
    pub has_work_panel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryTarget {
    Composer,
    SidebarRow(usize),
    SidebarFallback,
    WorkPanelFallback,
    TopBarFallback,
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

pub const fn focus_recovery_target(
    area: FocusArea,
    availability: RecoveryAvailability,
) -> RecoveryTarget {
    match area {
        FocusArea::Timeline | FocusArea::Composer => {
            if availability.has_composer {
                RecoveryTarget::Composer
            } else {
                RecoveryTarget::AreaOrRoot
            }
        }
        FocusArea::SidebarRow { index } => {
            match nearest_row_index(index, availability.sidebar_rows) {
                Some(target) => RecoveryTarget::SidebarRow(target),
                None => RecoveryTarget::SidebarFallback,
            }
        }
        FocusArea::SidebarControl => RecoveryTarget::SidebarFallback,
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
    fn b61_focus_origin_switches_on_key_and_pointer_press_not_pointer_move() {
        let state = FocusOriginState::new();
        assert_eq!(state.origin(), FocusOrigin::Pointer);
        let after_key = state.on_input(FocusInputKind::Key);
        assert_eq!(after_key.origin(), FocusOrigin::Keyboard);
        let after_move = after_key.on_input(FocusInputKind::PointerMove);
        assert_eq!(after_move.origin(), FocusOrigin::Keyboard);
        let after_press = after_move.on_input(FocusInputKind::PointerPress);
        assert_eq!(after_press.origin(), FocusOrigin::Pointer);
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
    fn b73_a33_focus_recovery_chooses_composer_nearest_sidebar_row_or_area() {
        let ready = RecoveryAvailability {
            sidebar_rows: 3,
            has_composer: true,
            has_work_panel: true,
        };
        assert_eq!(
            focus_recovery_target(FocusArea::Timeline, ready),
            RecoveryTarget::Composer
        );
        assert_eq!(
            focus_recovery_target(FocusArea::SidebarRow { index: 1 }, ready),
            RecoveryTarget::SidebarRow(1)
        );
        assert_eq!(
            focus_recovery_target(FocusArea::SidebarRow { index: 5 }, ready),
            RecoveryTarget::SidebarRow(2)
        );
        assert_eq!(
            focus_recovery_target(
                FocusArea::SidebarRow { index: 0 },
                RecoveryAvailability {
                    sidebar_rows: 0,
                    has_composer: true,
                    has_work_panel: false,
                }
            ),
            RecoveryTarget::SidebarFallback
        );
        assert_eq!(
            focus_recovery_target(FocusArea::WorkPanel, ready),
            RecoveryTarget::WorkPanelFallback
        );
        assert_eq!(
            focus_recovery_target(FocusArea::TopBar, ready),
            RecoveryTarget::TopBarFallback
        );
    }
}
