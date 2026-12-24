//! Title from the first message of a draft. Spec 10 B29 and E15.

use icu_normalizer::ComposingNormalizerBorrowed;
use unicode_segmentation::UnicodeSegmentation;

pub const TITLE_MAX_CODE_POINTS: usize = 50;
pub const TITLE_ELLIPSIS: &str = "...";

/// Build the thread title from the first message text. Spec 10 B29.
pub fn title_from_first_message(text: &str) -> String {
    let trimmed = text.trim();
    let collapsed = collapse_white_space(trimmed);
    let normalized = ComposingNormalizerBorrowed::new_nfc().normalize(&collapsed);
    if normalized.chars().count() <= TITLE_MAX_CODE_POINTS {
        return normalized.into_owned();
    }
    let cut = cut_at_grapheme(&normalized, TITLE_MAX_CODE_POINTS);
    let trimmed_end = cut.trim_end();
    format!("{trimmed_end}{TITLE_ELLIPSIS}")
}

fn collapse_white_space(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut in_white_space = false;
    for character in text.chars() {
        if character.is_whitespace() {
            if !in_white_space {
                collapsed.push(' ');
                in_white_space = true;
            }
        } else {
            collapsed.push(character);
            in_white_space = false;
        }
    }
    collapsed
}

fn cut_at_grapheme(text: &str, max_code_points: usize) -> &str {
    let mut used = 0_usize;
    let mut end = 0_usize;
    for (start, grapheme) in text.grapheme_indices(true) {
        let points = grapheme.chars().count();
        let Some(next) = used.checked_add(points) else {
            break;
        };
        if next > max_code_points {
            break;
        }
        used = next;
        end = start.saturating_add(grapheme.len());
    }
    text.get(..end).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMBINING_ACUTE: &str = "\u{0301}";
    const FAMILY: &str = "👨‍👩‍👧‍👦";

    #[test]
    fn b29_a2_letter_with_combining_mark_uses_nfc() {
        assert_eq!(title_from_first_message("cafe\u{0301}"), "café");
        let text = format!("{}e{COMBINING_ACUTE}", "a".repeat(49));
        let title = title_from_first_message(&text);
        assert_eq!(title.chars().count(), 50);
        assert!(title.ends_with('é'));
        assert!(!title.ends_with(TITLE_ELLIPSIS));
    }

    #[test]
    fn b29_a2_hangul_parts_compose_before_count() {
        assert_eq!(title_from_first_message("\u{1112}\u{1161}\u{11AB}"), "한");
        let text = "\u{1112}\u{1161}\u{11AB}".repeat(51);
        let title = title_from_first_message(&text);
        assert_eq!(title, format!("{}...", "한".repeat(50)));
    }

    #[test]
    fn b29_a2_composed_text_stays_the_same() {
        assert_eq!(title_from_first_message("Über café 한"), "Über café 한");
    }

    #[test]
    fn b29_e15_nfc_changes_the_count_around_the_limit() {
        let fifty = format!("e{COMBINING_ACUTE}").repeat(50);
        assert_eq!(title_from_first_message(&fifty), "é".repeat(50));
        let fifty_one = format!("e{COMBINING_ACUTE}").repeat(51);
        assert_eq!(
            title_from_first_message(&fifty_one),
            format!("{}...", "é".repeat(50))
        );
    }

    #[test]
    fn b29_a2_white_space_of_each_kind_collapses_and_trims() {
        let spaces = [
            ' ', '\t', '\n', '\r', '\u{000B}', '\u{000C}', '\u{0085}', '\u{00A0}', '\u{2003}',
            '\u{2028}', '\u{3000}',
        ];
        for space in spaces {
            let text = format!("{space}alpha{space}{space}beta{space}");
            assert_eq!(title_from_first_message(&text), "alpha beta");
        }
    }

    #[test]
    fn b29_e15_fifty_and_fifty_one_code_points() {
        let fifty = "a".repeat(50);
        assert_eq!(title_from_first_message(&fifty), fifty);
        let fifty_one = "a".repeat(51);
        assert_eq!(
            title_from_first_message(&fifty_one),
            format!("{}...", "a".repeat(50))
        );
        let spaced = format!("  {fifty}  ");
        assert_eq!(title_from_first_message(&spaced), fifty);
    }

    #[test]
    fn b29_e15_fifty_and_fifty_one_emoji_of_two_code_units() {
        let fifty = "😀".repeat(50);
        assert_eq!(title_from_first_message(&fifty), fifty);
        let fifty_one = "😀".repeat(51);
        assert_eq!(
            title_from_first_message(&fifty_one),
            format!("{}...", "😀".repeat(50))
        );
    }

    #[test]
    fn b29_a2_white_space_at_the_cut_goes_before_the_dots() {
        let text = format!("{} b", "a".repeat(49));
        assert_eq!(
            title_from_first_message(&text),
            format!("{}...", "a".repeat(49))
        );
        let spaced = format!("{}   b", "a".repeat(49));
        assert_eq!(
            title_from_first_message(&spaced),
            format!("{}...", "a".repeat(49))
        );
    }

    #[test]
    fn b29_a2_emoji_of_several_code_points_is_not_split_at_the_cut() {
        let text = format!("{}{FAMILY}", "a".repeat(47));
        assert_eq!(
            title_from_first_message(&text),
            format!("{}...", "a".repeat(47))
        );
        let exact = format!("{}{FAMILY}", "a".repeat(50));
        assert_eq!(
            title_from_first_message(&exact),
            format!("{}...", "a".repeat(50))
        );
    }

    #[test]
    fn b29_a2_combining_mark_grapheme_is_not_split_at_the_cut() {
        let text = format!("{}q{COMBINING_ACUTE}", "a".repeat(49));
        assert_eq!(
            title_from_first_message(&text),
            format!("{}...", "a".repeat(49))
        );
    }

    #[test]
    fn b29_e15_one_long_word_cuts_at_fifty_code_points() {
        let word = "x".repeat(120);
        assert_eq!(
            title_from_first_message(&word),
            format!("{}...", "x".repeat(50))
        );
    }
}
