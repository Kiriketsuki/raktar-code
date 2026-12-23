//! Pure timeline column and message fold sizes of spec 11 B46 and B47.

use crate::theme::{
    TIMELINE_COLUMN_MAX_WIDTH, TIMELINE_MESSAGE_BOX_FRACTION, TIMELINE_MESSAGE_FOLD_HEIGHT,
    TIMELINE_MESSAGE_FOLD_THRESHOLD, TIMELINE_NARROW_MARGIN, TIMELINE_NARROW_WINDOW,
    TIMELINE_SIDE_MARGIN,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnLayout {
    pub width: f32,
    pub side_margin: f32,
}

pub fn column_layout(window_width: f32) -> ColumnLayout {
    let required = if window_width < TIMELINE_NARROW_WINDOW {
        TIMELINE_NARROW_MARGIN
    } else {
        TIMELINE_SIDE_MARGIN
    };
    let width = (window_width - required * 2.0)
        .max(0.0)
        .min(TIMELINE_COLUMN_MAX_WIDTH);
    let side_margin = ((window_width - width) / 2.0).max(required);
    ColumnLayout { width, side_margin }
}

pub fn user_box_max_width(column_width: f32) -> f32 {
    column_width * TIMELINE_MESSAGE_BOX_FRACTION
}

pub fn text_is_foldable(text_height: f32) -> bool {
    text_height >= TIMELINE_MESSAGE_FOLD_THRESHOLD
}

pub fn shown_text_height(text_height: f32, expanded: bool) -> f32 {
    if text_is_foldable(text_height) && !expanded {
        TIMELINE_MESSAGE_FOLD_HEIGHT
    } else {
        text_height
    }
}
