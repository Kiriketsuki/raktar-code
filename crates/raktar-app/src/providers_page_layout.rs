//! Pure layout rules of the providers page.

use crate::settings_model::{SettingsFrame, navigation_width};
use crate::theme::{
    CONTENT_GAP, PROVIDERS_ARGUMENT_WIDTH, PROVIDERS_HALF_FIELD_WIDTH, PROVIDERS_NAME_WIDTH,
    PROVIDERS_RECORD_BELOW_WIDTH, PROVIDERS_RECORD_WIDTH, PROVIDERS_REMOVE_CONTROL_WIDTH,
    PROVIDERS_SENSITIVE_CONTROL_WIDTH, PROVIDERS_VALUE_WIDTH, SETTINGS_CONTENT_PADDING,
};

pub fn content_width(window_width: f32, window_height: f32) -> f32 {
    let frame = SettingsFrame::for_window(window_width, window_height);
    (frame.width - navigation_width(window_width) - 2.0 * SETTINGS_CONTENT_PADDING).max(0.0)
}

pub fn record_below_form(content_width: f32) -> bool {
    content_width < PROVIDERS_RECORD_BELOW_WIDTH
}

pub fn form_width(content_width: f32) -> f32 {
    if record_below_form(content_width) {
        content_width.max(0.0)
    } else {
        (content_width - CONTENT_GAP - PROVIDERS_RECORD_WIDTH).max(0.0)
    }
}

pub fn half_field_width(content_width: f32) -> f32 {
    ((form_width(content_width) - CONTENT_GAP) / 2.0).clamp(0.0, PROVIDERS_HALF_FIELD_WIDTH)
}

pub fn argument_field_width(content_width: f32) -> f32 {
    (form_width(content_width) - CONTENT_GAP - PROVIDERS_REMOVE_CONTROL_WIDTH)
        .clamp(0.0, PROVIDERS_ARGUMENT_WIDTH)
}

pub fn variable_field_widths(content_width: f32) -> (f32, f32) {
    let available = (form_width(content_width)
        - 3.0 * CONTENT_GAP
        - PROVIDERS_SENSITIVE_CONTROL_WIDTH
        - PROVIDERS_REMOVE_CONTROL_WIDTH)
        .max(0.0);
    let scale = (available / (PROVIDERS_NAME_WIDTH + PROVIDERS_VALUE_WIDTH)).min(1.0);
    (PROVIDERS_NAME_WIDTH * scale, PROVIDERS_VALUE_WIDTH * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o3_record_moves_below_form_below_700_content_width() {
        assert!(record_below_form(699.0));
        assert!(!record_below_form(700.0));
    }

    #[test]
    fn o3_fields_shrink_when_content_width_is_small() {
        assert!(form_width(312.0) < form_width(748.0));
        assert!(half_field_width(312.0) < PROVIDERS_HALF_FIELD_WIDTH);
        assert!(argument_field_width(312.0) < PROVIDERS_ARGUMENT_WIDTH);
        let (name, value) = variable_field_widths(312.0);
        assert!(name < PROVIDERS_NAME_WIDTH && value < PROVIDERS_VALUE_WIDTH);
        assert_eq!(
            variable_field_widths(564.0),
            (PROVIDERS_NAME_WIDTH, PROVIDERS_VALUE_WIDTH)
        );
    }

    #[test]
    fn o3_content_width_uses_frame_and_navigation() {
        assert!((content_width(1100.0, 780.0) - 748.0).abs() < 0.01);
        assert!(record_below_form(content_width(1000.0, 740.0)));
        assert!(record_below_form(content_width(700.0, 600.0)));
    }
}
