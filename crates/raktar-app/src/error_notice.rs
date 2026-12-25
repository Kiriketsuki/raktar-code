//! Origin and plain-text preparation for error and failure views of spec 08 B5, B18, B70, E3 and E6.

use crate::control_pictures::control_pictures;

/// Character cap for dynamic error and failure messages shown in labels and view text.
pub const ERROR_DISPLAY_MAX_CHARS: usize = 300;
pub const ERROR_DISPLAY_ELLIPSIS: &str = "...";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorOrigin {
    Startup,
    Running,
}

/// Clean control characters and cap length so drawn text and screen-reader labels match.
pub fn prepare_display_text(text: &str) -> String {
    let pictured = control_pictures(text);
    let flat: String = pictured
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let single_line = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.chars().count() <= ERROR_DISPLAY_MAX_CHARS {
        return single_line;
    }
    let keep = ERROR_DISPLAY_MAX_CHARS.saturating_sub(ERROR_DISPLAY_ELLIPSIS.chars().count());
    let mut cut: String = single_line.chars().take(keep).collect();
    cut.push_str(ERROR_DISPLAY_ELLIPSIS);
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b70_prepare_display_text_keeps_plain_text_and_cleans_controls() {
        let plain = "another live server owns the state home";
        assert_eq!(prepare_display_text(plain), plain);
        let cleaned = prepare_display_text("fail\u{0000}now\u{001B}[31m\r\nline2\u{007F}\u{0085}");
        assert_eq!(cleaned, "fail\u{2400}now\u{241B}[31m line2\u{2421}");
        assert!(!cleaned.chars().any(char::is_control));
        assert_eq!(prepare_display_text("  \t\r\n  "), "");
    }

    #[test]
    fn b70_prepare_display_text_caps_long_unicode_text() {
        let long = "é".repeat(ERROR_DISPLAY_MAX_CHARS + 50);
        let cut = prepare_display_text(&long);
        assert_eq!(cut.chars().count(), ERROR_DISPLAY_MAX_CHARS);
        assert!(cut.ends_with(ERROR_DISPLAY_ELLIPSIS));
    }
}
