//! Pure width layout of the row below the composer text field. Spec 10 B78, B79.

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComposerRowLayout {
    pub inner_width: f32,
    pub send_width: f32,
    pub mode_width: f32,
    pub chooser_width: f32,
    pub shows_mode_beside_chooser: bool,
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
pub fn composer_row_layout(width: f32, shows_mode_beside_chooser: bool) -> ComposerRowLayout {
    let inner_width = (width - 2.0 * theme::COMPOSER_ROW_PADDING_X).max(0.0);
    let send_width = theme::COMPOSER_SEND_WIDTH.min(inner_width);
    let mut remaining = (inner_width - send_width - theme::COMPOSER_ROW_GAP).max(0.0);
    let mode_width = if shows_mode_beside_chooser {
        let width = remaining.min(theme::COMPOSER_MODE_MAX_WIDTH).max(0.0);
        remaining = (remaining - width - theme::COMPOSER_ROW_GAP).max(0.0);
        width
    } else {
        0.0
    };
    let chooser_width = remaining.min(theme::COMPOSER_CHOOSER_MAX_WIDTH).max(0.0);
    ComposerRowLayout {
        inner_width,
        send_width,
        mode_width,
        chooser_width,
        shows_mode_beside_chooser,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{COMPOSER_ROW_WIDTH_NARROW, COMPOSER_ROW_WIDTH_WIDE};

    #[test]
    fn b78_narrow_400_and_wide_1100_keep_send_in_view_and_cut_names() {
        for width in [COMPOSER_ROW_WIDTH_NARROW, COMPOSER_ROW_WIDTH_WIDE] {
            for shows_mode in [false, true] {
                let layout = composer_row_layout(width, shows_mode);
                assert!(layout.send_width > 0.0);
                assert!(layout.chooser_width > 0.0);
                assert!(layout.used_width() <= layout.inner_width + f32::EPSILON);
                assert!(layout.chooser_width <= theme::COMPOSER_CHOOSER_MAX_WIDTH + f32::EPSILON);
                if shows_mode {
                    assert!(layout.mode_width > 0.0);
                    assert!(layout.mode_width <= theme::COMPOSER_MODE_MAX_WIDTH + f32::EPSILON);
                } else {
                    assert_eq!(layout.mode_width, 0.0);
                }
            }
        }
        let narrow = composer_row_layout(COMPOSER_ROW_WIDTH_NARROW, true);
        assert!(narrow.chooser_width < theme::COMPOSER_CHOOSER_MAX_WIDTH);
        let wide = composer_row_layout(COMPOSER_ROW_WIDTH_WIDE, true);
        assert_eq!(wide.chooser_width, theme::COMPOSER_CHOOSER_MAX_WIDTH);
        assert_eq!(wide.mode_width, theme::COMPOSER_MODE_MAX_WIDTH);
    }
}
