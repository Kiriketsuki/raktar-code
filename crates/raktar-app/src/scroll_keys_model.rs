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
}
