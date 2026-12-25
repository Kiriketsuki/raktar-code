//! Origin and plain-text preparation for error and failure views of spec 08 B5, B18, B70, E3 and E6.

use crate::control_pictures::control_pictures;

/// Character cap against unbounded error and failure messages in labels and drawn text.
pub const ERROR_DISPLAY_MAX_CHARS: usize = 2_000;
pub const ERROR_DISPLAY_TRUNCATED_LINE: &str = "The text is longer.";
const CR_PICTURE: char = '\u{240D}';
const CONTROL_SIGN_FALLBACK: char = '\u{2426}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorOrigin {
    Startup,
    Running,
}

/// Keep line breaks and spaces, show other control characters as signs, and cap unbounded text.
pub fn prepare_display_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let pictured = control_pictures(&normalized);
    let cleaned: String = pictured
        .chars()
        .map(|ch| match ch {
            '\n' | '\t' => ch,
            '\r' => CR_PICTURE,
            other if other.is_control() => CONTROL_SIGN_FALLBACK,
            other => other,
        })
        .collect();
    if cleaned.chars().count() <= ERROR_DISPLAY_MAX_CHARS {
        return cleaned;
    }
    let suffix_chars = 1 + ERROR_DISPLAY_TRUNCATED_LINE.chars().count();
    let keep = ERROR_DISPLAY_MAX_CHARS.saturating_sub(suffix_chars);
    let mut cut: String = cleaned.chars().take(keep).collect();
    if !cut.ends_with('\n') {
        cut.push('\n');
    }
    cut.push_str(ERROR_DISPLAY_TRUNCATED_LINE);
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIX_HUNDRED_CHARS: usize = 600;
    const THREE_THOUSAND_CHARS: usize = 3_000;

    #[test]
    fn b70_prepare_display_text_keeps_lines_spaces_and_600_chars_in_full() {
        let two_lines = "first  line\r\nsecond  line";
        assert_eq!(prepare_display_text(two_lines), "first  line\nsecond  line");
        let full = "a".repeat(SIX_HUNDRED_CHARS);
        assert_eq!(prepare_display_text(&full), full);
        let cleaned =
            prepare_display_text("fail\u{0000}now\u{001B}[31m\r\nline2\u{007F}\r\u{0085}");
        assert_eq!(
            cleaned,
            "fail\u{2400}now\u{241B}[31m\nline2\u{2421}\u{240D}\u{2426}"
        );
        assert!(!cleaned.chars().any(|ch| ch.is_control() && ch != '\n'));
    }

    #[test]
    fn b70_prepare_display_text_caps_3000_chars_with_plain_last_line() {
        let long = "é".repeat(THREE_THOUSAND_CHARS);
        let cut = prepare_display_text(&long);
        assert!(cut.chars().count() <= ERROR_DISPLAY_MAX_CHARS);
        assert_eq!(cut.lines().last(), Some(ERROR_DISPLAY_TRUNCATED_LINE));
        assert!(cut.ends_with(ERROR_DISPLAY_TRUNCATED_LINE));
    }
}
