//! Pure width and popup layout of the composer row and below-composer mode control.
//! Spec 10 B78, B79, A19 and A20.

use crate::permission_mode_view::ModePlacement;
use crate::theme;

const POPUP_BORDER_HEIGHT: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupVertical {
    AboveField,
    AboveControl,
    BelowControl,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupPlacement {
    pub field_height: f32,
    pub vertical: PopupVertical,
    pub align_right: bool,
    pub max_height: f32,
}

impl Default for PopupPlacement {
    fn default() -> Self {
        Self {
            field_height: 0.0,
            vertical: PopupVertical::AboveControl,
            align_right: false,
            max_height: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComposerRowLayout {
    pub inner_width: f32,
    pub send_width: f32,
    pub mode_width: f32,
    pub chooser_width: f32,
    pub below_mode_width: f32,
}

impl ComposerRowLayout {
    pub fn used_width(&self) -> f32 {
        let mut total = self.send_width;
        if self.chooser_width > 0.0 {
            total += theme::COMPOSER_ROW_GAP + self.chooser_width;
        }
        if self.mode_width > 0.0 {
            total += theme::COMPOSER_ROW_GAP + self.mode_width;
        }
        total
    }
}

/// Send keeps its place first. Names take the rest and get cut at their limit.
pub fn composer_row_layout(width: f32, placement: ModePlacement) -> ComposerRowLayout {
    let inner_width = (width - 2.0 * theme::COMPOSER_ROW_PADDING_X).max(0.0);
    let send_width = theme::COMPOSER_SEND_WIDTH.min(inner_width);
    let mut remaining = (inner_width - send_width - theme::COMPOSER_ROW_GAP).max(0.0);
    let (mode_width, below_mode_width) = match placement {
        ModePlacement::BesideChooser => {
            let width = remaining.clamp(0.0, theme::COMPOSER_MODE_MAX_WIDTH);
            remaining = (remaining - width - theme::COMPOSER_ROW_GAP).max(0.0);
            (width, 0.0)
        }
        ModePlacement::BelowComposer => {
            (0.0, inner_width.clamp(0.0, theme::COMPOSER_MODE_MAX_WIDTH))
        }
        ModePlacement::ChooserOnly => (0.0, 0.0),
    };
    let chooser_width = remaining.clamp(0.0, theme::COMPOSER_CHOOSER_MAX_WIDTH);
    ComposerRowLayout {
        inner_width,
        send_width,
        mode_width,
        chooser_width,
        below_mode_width,
    }
}

/// Place a popup anchored to the chooser or the in-row mode button.
pub fn row_popup_placement(field_top: f32, field_height: f32, top_limit: f32) -> PopupPlacement {
    let room = (field_top - top_limit - theme::CONTENT_GAP).max(0.0);
    if room >= theme::CHOOSER_LIST_MIN_HEIGHT {
        PopupPlacement {
            field_height,
            vertical: PopupVertical::AboveField,
            align_right: false,
            max_height: room.clamp(
                theme::CHOOSER_LIST_MIN_HEIGHT,
                theme::CHOOSER_LIST_MAX_HEIGHT,
            ),
        }
    } else {
        PopupPlacement {
            field_height,
            vertical: PopupVertical::AboveControl,
            align_right: false,
            max_height: 0.0,
        }
    }
}

/// Place the popup of the mode control below a draft composer on the side with space.
pub fn below_mode_popup_placement(
    control_top: f32,
    window_height: f32,
    top_limit: f32,
    mode_count: usize,
    banner_below: bool,
) -> PopupPlacement {
    let control_bottom = control_top + theme::COMPOSER_ROW_HEIGHT;
    let room_below = if banner_below {
        0.0
    } else {
        (window_height - control_bottom - theme::COMPOSER_ROW_GAP).max(0.0)
    };
    let room_above = (control_top - top_limit - theme::COMPOSER_ROW_GAP).max(0.0);
    let needed_height =
        (mode_count.max(1) as f32) * theme::COMPOSER_ROW_HEIGHT + POPUP_BORDER_HEIGHT;
    let (vertical, available) =
        if room_below >= needed_height || (room_below > room_above && room_below > 0.0) {
            (PopupVertical::BelowControl, room_below)
        } else {
            (PopupVertical::AboveControl, room_above)
        };
    PopupPlacement {
        field_height: 0.0,
        vertical,
        align_right: true,
        max_height: available.min(theme::CHOOSER_LIST_MAX_HEIGHT).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPOSER_ROW_WIDTH_NARROW: f32 = 400.0;
    const COMPOSER_ROW_WIDTH_WIDE: f32 = 1100.0;
    const SMALL_WINDOW_HEIGHT: f32 = 360.0;
    const NORMAL_WINDOW_HEIGHT: f32 = 780.0;
    const LOCAL_MODE_COUNT: usize = 3;

    #[test]
    fn b78_b79_narrow_and_wide_keep_send_in_view_and_separate_mode_places() {
        let placements = [
            ModePlacement::ChooserOnly,
            ModePlacement::BesideChooser,
            ModePlacement::BelowComposer,
        ];
        for width in [COMPOSER_ROW_WIDTH_NARROW, COMPOSER_ROW_WIDTH_WIDE] {
            for placement in placements {
                let layout = composer_row_layout(width, placement);
                assert!(layout.send_width > 0.0);
                assert!(layout.chooser_width > 0.0);
                assert!(layout.used_width() <= layout.inner_width + f32::EPSILON);
                assert!(layout.chooser_width <= theme::COMPOSER_CHOOSER_MAX_WIDTH + f32::EPSILON);
                assert!(
                    !(layout.mode_width > 0.0 && layout.below_mode_width > 0.0),
                    "layout must never show two mode controls at once: {layout:?}"
                );
                match placement {
                    ModePlacement::BesideChooser => {
                        assert!(layout.mode_width > 0.0);
                        assert!(layout.mode_width <= theme::COMPOSER_MODE_MAX_WIDTH + f32::EPSILON);
                        assert_eq!(layout.below_mode_width, 0.0);
                    }
                    ModePlacement::BelowComposer => {
                        assert_eq!(layout.mode_width, 0.0);
                        assert!(layout.below_mode_width > 0.0);
                        assert!(
                            layout.below_mode_width
                                <= theme::COMPOSER_MODE_MAX_WIDTH + f32::EPSILON
                        );
                        assert!(layout.below_mode_width <= layout.inner_width + f32::EPSILON);
                    }
                    ModePlacement::ChooserOnly => {
                        assert_eq!(layout.mode_width, 0.0);
                        assert_eq!(layout.below_mode_width, 0.0);
                    }
                }
            }
        }
        let narrow_thread =
            composer_row_layout(COMPOSER_ROW_WIDTH_NARROW, ModePlacement::BesideChooser);
        let narrow_draft =
            composer_row_layout(COMPOSER_ROW_WIDTH_NARROW, ModePlacement::BelowComposer);
        assert!(narrow_thread.chooser_width < theme::COMPOSER_CHOOSER_MAX_WIDTH);
        assert!(narrow_draft.chooser_width > narrow_thread.chooser_width);
        let wide = composer_row_layout(COMPOSER_ROW_WIDTH_WIDE, ModePlacement::BesideChooser);
        assert_eq!(wide.chooser_width, theme::COMPOSER_CHOOSER_MAX_WIDTH);
        assert_eq!(wide.mode_width, theme::COMPOSER_MODE_MAX_WIDTH);
    }

    #[test]
    fn b79_below_mode_popup_opens_below_when_space_fits_and_above_in_small_window() {
        let normal = below_mode_popup_placement(
            430.0,
            NORMAL_WINDOW_HEIGHT,
            theme::TOP_BAR_HEIGHT,
            LOCAL_MODE_COUNT,
            false,
        );
        assert_eq!(normal.vertical, PopupVertical::BelowControl);
        assert!(normal.align_right);
        assert!(normal.max_height >= 98.0);

        let small = below_mode_popup_placement(
            270.0,
            SMALL_WINDOW_HEIGHT,
            theme::TOP_BAR_HEIGHT,
            LOCAL_MODE_COUNT,
            false,
        );
        assert_eq!(small.vertical, PopupVertical::AboveControl);
        assert!(small.align_right);
        assert!(small.max_height <= 270.0 - theme::TOP_BAR_HEIGHT - theme::COMPOSER_ROW_GAP + 0.5);

        let with_banner = below_mode_popup_placement(
            430.0,
            NORMAL_WINDOW_HEIGHT,
            theme::TOP_BAR_HEIGHT,
            LOCAL_MODE_COUNT,
            true,
        );
        assert_eq!(with_banner.vertical, PopupVertical::AboveControl);
        assert!(with_banner.align_right);
    }
}
