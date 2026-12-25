//! Visible text of an approval card. Spec 12 B29 to B31 and B34.

use icu_properties::props::{
    DefaultIgnorableCodePoint, EmojiModifier, ExtendedPictographic, GeneralCategory,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use unicode_segmentation::UnicodeSegmentation;

pub const MAX_UTF16_UNITS: usize = 100_000;
pub const END_UTF16_UNITS: usize = 4_000;
pub const START_MAX_NAMES: usize = 2_000;
pub const END_MAX_NAMES: usize = 200;
const ZERO_WIDTH_JOINER: char = '\u{200D}';
const VARIATION_SELECTOR_TEXT: char = '\u{FE0E}';
const VARIATION_SELECTOR_EMOJI: char = '\u{FE0F}';
const COMBINING_KEYCAP: char = '\u{20E3}';

#[cfg(test)]
thread_local! {
    static PARSE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_parse() {
    PARSE_COUNT.with(|count| count.set(count.get().saturating_add(1)));
}

#[cfg(test)]
pub(crate) fn reset_parse_count() {
    PARSE_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn parse_count() -> usize {
    PARSE_COUNT.with(std::cell::Cell::get)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalTextPart {
    Plain(String),
    Named(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalText {
    pub parts: Vec<ApprovalTextPart>,
    pub cut_after_part: Option<usize>,
    pub hidden_code_units: usize,
}

impl ApprovalText {
    pub fn parse(text: &str) -> Self {
        #[cfg(test)]
        note_parse();
        let chars: Vec<char> = text.chars().collect();
        let names: Vec<Option<String>> = classify_names(&chars);
        let spans = grapheme_spans(text, &names);
        let total_units: usize = spans.iter().map(|span| span.utf16).sum();
        let total_names: usize = spans.iter().map(|span| span.named).sum();
        let cut = total_units > MAX_UTF16_UNITS || total_names > START_MAX_NAMES;
        if !cut {
            return Self {
                parts: parts_for(&chars, &names, 0, chars.len()),
                cut_after_part: None,
                hidden_code_units: 0,
            };
        }
        cut_parts(&chars, &names, &spans, total_units)
    }

    pub fn plain_text(&self) -> String {
        let mut text = String::new();
        for part in &self.parts {
            match part {
                ApprovalTextPart::Plain(plain) => text.push_str(plain),
                ApprovalTextPart::Named(name) => text.push_str(name),
            }
        }
        text
    }

    pub fn display_text(&self) -> String {
        let mut text = String::new();
        for (index, part) in self.parts.iter().enumerate() {
            if self.cut_after_part == Some(index) {
                text.push_str(&crate::approval_texts::hidden_units_text(
                    self.hidden_code_units,
                ));
            }
            match part {
                ApprovalTextPart::Plain(plain) => text.push_str(plain),
                ApprovalTextPart::Named(name) => text.push_str(name),
            }
        }
        if self.cut_after_part == Some(self.parts.len()) {
            text.push_str(&crate::approval_texts::hidden_units_text(
                self.hidden_code_units,
            ));
        }
        text
    }

    pub fn named_count(&self) -> usize {
        self.parts
            .iter()
            .filter(|part| matches!(part, ApprovalTextPart::Named(_)))
            .count()
    }
}

struct CharSpan {
    char_start: usize,
    char_end: usize,
    utf16: usize,
    named: usize,
}

fn classify_names(chars: &[char]) -> Vec<Option<String>> {
    let categories = CodePointMapData::<GeneralCategory>::new();
    let ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let pictographic = CodePointSetData::new::<ExtendedPictographic>();
    let modifiers = CodePointSetData::new::<EmojiModifier>();
    chars
        .iter()
        .enumerate()
        .map(|(index, ch)| {
            if is_named(
                chars,
                index,
                &categories,
                &ignorable,
                &pictographic,
                &modifiers,
            ) {
                Some(name_of(*ch))
            } else {
                None
            }
        })
        .collect()
}

fn is_named(
    chars: &[char],
    index: usize,
    categories: &icu_properties::CodePointMapDataBorrowed<'static, GeneralCategory>,
    ignorable: &icu_properties::CodePointSetDataBorrowed<'static>,
    pictographic: &icu_properties::CodePointSetDataBorrowed<'static>,
    modifiers: &icu_properties::CodePointSetDataBorrowed<'static>,
) -> bool {
    let Some(ch) = chars.get(index).copied() else {
        return false;
    };
    if ch == '\n' || ch == '\t' {
        return false;
    }
    if ch == ZERO_WIDTH_JOINER {
        return !(pictograph_before_joiner(chars, index, pictographic, modifiers)
            && next_is_pictograph(chars, index, pictographic));
    }
    if ch == VARIATION_SELECTOR_TEXT || ch == VARIATION_SELECTOR_EMOJI {
        return !(previous_is_pictograph(chars, index, pictographic)
            || is_keycap_selector(chars, index));
    }
    is_invisible_property(ch, categories, ignorable)
}

fn pictograph_before_joiner(
    chars: &[char],
    index: usize,
    pictographic: &icu_properties::CodePointSetDataBorrowed<'static>,
    modifiers: &icu_properties::CodePointSetDataBorrowed<'static>,
) -> bool {
    let mut cursor = index;
    while cursor > 0 {
        cursor = cursor.saturating_sub(1);
        let Some(ch) = chars.get(cursor).copied() else {
            return false;
        };
        if ch == VARIATION_SELECTOR_EMOJI || ch == VARIATION_SELECTOR_TEXT || modifiers.contains(ch)
        {
            continue;
        }
        return pictographic.contains(ch);
    }
    false
}

fn previous_is_pictograph(
    chars: &[char],
    index: usize,
    pictographic: &icu_properties::CodePointSetDataBorrowed<'static>,
) -> bool {
    index
        .checked_sub(1)
        .and_then(|at| chars.get(at))
        .is_some_and(|ch| pictographic.contains(*ch))
}

fn next_is_pictograph(
    chars: &[char],
    index: usize,
    pictographic: &icu_properties::CodePointSetDataBorrowed<'static>,
) -> bool {
    chars
        .get(index.saturating_add(1))
        .is_some_and(|ch| pictographic.contains(*ch))
}

fn is_keycap_selector(chars: &[char], index: usize) -> bool {
    let previous = index.checked_sub(1).and_then(|at| chars.get(at)).copied();
    let next = chars.get(index.saturating_add(1)).copied();
    previous.is_some_and(is_keycap_base) && next == Some(COMBINING_KEYCAP)
}

fn is_keycap_base(ch: char) -> bool {
    matches!(ch, '0'..='9' | '#' | '*')
}

fn is_invisible_property(
    ch: char,
    categories: &icu_properties::CodePointMapDataBorrowed<'static, GeneralCategory>,
    ignorable: &icu_properties::CodePointSetDataBorrowed<'static>,
) -> bool {
    matches!(
        categories.get(ch),
        GeneralCategory::Control
            | GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
    ) || ignorable.contains(ch)
}

fn name_of(ch: char) -> String {
    match ch {
        '\r' => "\\r".to_string(),
        '\u{0008}' => "\\b".to_string(),
        '\u{001B}' => "\\e".to_string(),
        _ => format!("U+{:04X}", u32::from(ch)),
    }
}

fn grapheme_spans(text: &str, names: &[Option<String>]) -> Vec<CharSpan> {
    let mut spans = Vec::new();
    let mut char_cursor = 0usize;
    for (_byte, grapheme) in text.grapheme_indices(true) {
        let count = grapheme.chars().count();
        let utf16: usize = grapheme.chars().map(char::len_utf16).sum();
        let named = names
            .iter()
            .skip(char_cursor)
            .take(count)
            .filter(|name| name.is_some())
            .count();
        let char_end = char_cursor.saturating_add(count);
        if named > END_MAX_NAMES || utf16 > END_UTF16_UNITS {
            push_char_spans(&mut spans, grapheme, char_cursor, names);
        } else {
            spans.push(CharSpan {
                char_start: char_cursor,
                char_end,
                utf16,
                named,
            });
        }
        char_cursor = char_end;
    }
    spans
}

fn push_char_spans(
    spans: &mut Vec<CharSpan>,
    grapheme: &str,
    start_char: usize,
    names: &[Option<String>],
) {
    for (offset, ch) in grapheme.chars().enumerate() {
        let char_start = start_char.saturating_add(offset);
        let named = if names.get(char_start).is_some_and(|name| name.is_some()) {
            1
        } else {
            0
        };
        spans.push(CharSpan {
            char_start,
            char_end: char_start.saturating_add(1),
            utf16: ch.len_utf16(),
            named,
        });
    }
}

fn cut_parts(
    chars: &[char],
    names: &[Option<String>],
    spans: &[CharSpan],
    total_units: usize,
) -> ApprovalText {
    let (end_start, end_units) = end_suffix(spans);
    let end_char_start = spans
        .get(end_start)
        .map_or(chars.len(), |span| span.char_start);
    let max_start_units = MAX_UTF16_UNITS
        .saturating_sub(end_units)
        .min(total_units.saturating_sub(end_units));
    let mut start_count = start_prefix(spans, end_start, max_start_units);
    let start_units = units_before(spans, start_count);
    let mut hidden = total_units
        .saturating_sub(start_units)
        .saturating_sub(end_units);
    if hidden == 0 && start_count > 0 {
        start_count = start_count.saturating_sub(1);
        hidden = total_units
            .saturating_sub(units_before(spans, start_count))
            .saturating_sub(end_units);
    }
    let start_char_end = start_count
        .checked_sub(1)
        .and_then(|last| spans.get(last))
        .map_or(0, |span| span.char_end);
    let mut parts = parts_for(chars, names, 0, start_char_end);
    let cut_after_part = parts.len();
    parts.extend(parts_for(chars, names, end_char_start, chars.len()));
    ApprovalText {
        parts,
        cut_after_part: Some(cut_after_part),
        hidden_code_units: hidden,
    }
}

fn end_suffix(spans: &[CharSpan]) -> (usize, usize) {
    let mut units = 0usize;
    let mut named = 0usize;
    let mut count = 0usize;
    for span in spans.iter().rev() {
        let next_units = units.saturating_add(span.utf16);
        let next_named = named.saturating_add(span.named);
        if next_units > END_UTF16_UNITS || next_named > END_MAX_NAMES {
            break;
        }
        units = next_units;
        named = next_named;
        count = count.saturating_add(1);
    }
    (spans.len().saturating_sub(count), units)
}

fn start_prefix(spans: &[CharSpan], end_start: usize, max_units: usize) -> usize {
    let mut units = 0usize;
    let mut named = 0usize;
    let mut count = 0usize;
    for span in spans.iter().take(end_start) {
        let next_units = units.saturating_add(span.utf16);
        let next_named = named.saturating_add(span.named);
        if next_units > max_units || next_named > START_MAX_NAMES {
            break;
        }
        units = next_units;
        named = next_named;
        count = count.saturating_add(1);
    }
    count
}

fn units_before(spans: &[CharSpan], count: usize) -> usize {
    spans
        .iter()
        .take(count)
        .map(|span| span.utf16)
        .sum::<usize>()
}

fn parts_for(
    chars: &[char],
    names: &[Option<String>],
    start: usize,
    end: usize,
) -> Vec<ApprovalTextPart> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    for (index, ch) in chars
        .iter()
        .enumerate()
        .skip(start)
        .take(end.saturating_sub(start))
    {
        match names.get(index).and_then(|name| name.as_ref()) {
            Some(name) => {
                if !plain.is_empty() {
                    parts.push(ApprovalTextPart::Plain(std::mem::take(&mut plain)));
                }
                parts.push(ApprovalTextPart::Named(name.clone()));
            }
            None => plain.push(*ch),
        }
    }
    if !plain.is_empty() {
        parts.push(ApprovalTextPart::Plain(plain));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part_text(part: &ApprovalTextPart) -> String {
        match part {
            ApprovalTextPart::Plain(text) => text.clone(),
            ApprovalTextPart::Named(name) => name.clone(),
        }
    }

    fn names_of(text: &str) -> Vec<String> {
        ApprovalText::parse(text)
            .parts
            .into_iter()
            .filter_map(|part| match part {
                ApprovalTextPart::Named(name) => Some(name),
                ApprovalTextPart::Plain(_) => None,
            })
            .collect()
    }

    #[test]
    fn b31_names_each_invisible_character_and_keeps_lf_and_tab() {
        let cases = [
            ("\r", "\\r"),
            ("\u{0008}", "\\b"),
            ("\u{001B}", "\\e"),
            ("\u{0000}", "U+0000"),
            ("\u{0001}", "U+0001"),
            ("\u{007F}", "U+007F"),
            ("\u{0085}", "U+0085"),
            ("\u{2028}", "U+2028"),
            ("\u{2029}", "U+2029"),
            ("\u{202E}", "U+202E"),
            ("\u{2066}", "U+2066"),
            ("\u{2067}", "U+2067"),
            ("\u{2068}", "U+2068"),
            ("\u{2069}", "U+2069"),
            ("\u{200B}", "U+200B"),
            ("\u{200E}", "U+200E"),
            ("\u{00AD}", "U+00AD"),
            ("\u{FEFF}", "U+FEFF"),
            ("\u{2060}", "U+2060"),
            ("\u{E0072}", "U+E0072"),
        ];
        for (text, expected) in cases {
            assert_eq!(names_of(text), vec![expected.to_string()], "text {text:?}");
        }
        assert_eq!(names_of("line\n\tnext"), Vec::<String>::new());
        let text = ApprovalText::parse("a\r\nb");
        assert_eq!(
            text.parts,
            vec![
                ApprovalTextPart::Plain("a".to_string()),
                ApprovalTextPart::Named("\\r".to_string()),
                ApprovalTextPart::Plain("\nb".to_string()),
            ]
        );
    }

    #[test]
    fn b31_keeps_joiners_and_selectors_only_inside_an_emoji() {
        assert!(names_of("👩\u{200D}💻").is_empty());
        assert_eq!(names_of("a\u{200D}b"), vec!["U+200D".to_string()]);
        assert_eq!(names_of("\u{200D}"), vec!["U+200D".to_string()]);
        assert!(names_of("❤\u{FE0F}").is_empty());
        assert!(names_of("❤\u{FE0E}").is_empty());
        assert_eq!(names_of("\u{FE0F}"), vec!["U+FE0F".to_string()]);
        assert_eq!(names_of("\u{FE0E}"), vec!["U+FE0E".to_string()]);
        assert_eq!(names_of("a\u{FE0F}b"), vec!["U+FE0F".to_string()]);
        assert_eq!(names_of("kill 1\u{200D}2"), vec!["U+200D".to_string()]);
        assert_eq!(names_of("rm file1\u{FE0F}"), vec!["U+FE0F".to_string()]);
        assert!(names_of("❤\u{FE0F}\u{200D}🔥").is_empty());
        assert!(names_of("👩🏽\u{200D}💻").is_empty());
        assert!(names_of("1\u{FE0F}\u{20E3}").is_empty());
        assert!(names_of("#\u{FE0F}\u{20E3}").is_empty());
        assert!(names_of("*\u{FE0F}\u{20E3}").is_empty());
        assert_eq!(names_of("1\u{FE0F}x"), vec!["U+FE0F".to_string()]);
        assert_eq!(names_of("1\u{200D}2\u{20E3}"), vec!["U+200D".to_string()]);
    }

    #[test]
    fn b30_shows_full_text_at_100_000_units_and_cuts_at_100_001() {
        let full = "a".repeat(MAX_UTF16_UNITS);
        let parsed = ApprovalText::parse(&full);
        assert_eq!(parsed.cut_after_part, None);
        assert_eq!(parsed.hidden_code_units, 0);
        assert_eq!(parsed.plain_text().len(), MAX_UTF16_UNITS);

        let longer = "a".repeat(MAX_UTF16_UNITS + 1);
        let parsed = ApprovalText::parse(&longer);
        assert_eq!(parsed.cut_after_part, Some(1));
        assert_eq!(parsed.hidden_code_units, 1);
        let parts = parsed.parts;
        assert_eq!(parts.len(), 2);
        assert_eq!(
            parts.first(),
            Some(&ApprovalTextPart::Plain(
                "a".repeat(MAX_UTF16_UNITS - END_UTF16_UNITS)
            ))
        );
        assert_eq!(
            parts.get(1),
            Some(&ApprovalTextPart::Plain("a".repeat(END_UTF16_UNITS)))
        );
    }

    #[test]
    fn b30_cut_does_not_split_a_surrogate_pair() {
        let mut text = "a".repeat(95_999);
        text.push('😀');
        text.push_str(&"b".repeat(4_001));
        let parsed = ApprovalText::parse(&text);
        assert_eq!(parsed.hidden_code_units, 3);
        let parts = parsed.parts;
        assert_eq!(parts.len(), 2);
        assert_eq!(
            parts.first(),
            Some(&ApprovalTextPart::Plain("a".repeat(95_999)))
        );
        assert_eq!(
            parts.get(1),
            Some(&ApprovalTextPart::Plain("b".repeat(END_UTF16_UNITS)))
        );

        let mut end_case = "a".repeat(96_000);
        end_case.push_str(&"b".repeat(3_999));
        end_case.push('😀');
        let parsed = ApprovalText::parse(&end_case);
        assert_eq!(parsed.hidden_code_units, 1);
        let end_text = parsed.parts.last().map(part_text).unwrap_or_default();
        assert_eq!(end_text.chars().count(), 3_999);
        assert!(end_text.ends_with('😀'));
    }

    #[test]
    fn b30_cut_does_not_split_an_emoji_sequence() {
        let mut text = "a".repeat(95_999);
        text.push_str("👩\u{200D}💻");
        text.push_str(&"b".repeat(4_001));
        let parsed = ApprovalText::parse(&text);
        assert_eq!(parsed.hidden_code_units, 6);
        assert_eq!(parsed.named_count(), 0);
        let start = parsed.parts.first().map(part_text);
        assert_eq!(start, Some("a".repeat(95_999)));
        let end = parsed.parts.last().map(part_text);
        assert_eq!(end, Some("b".repeat(END_UTF16_UNITS)));
    }

    #[test]
    fn b31_cuts_a_long_row_of_hidden_characters_by_2000_and_200_groups() {
        let text = "\u{200B}".repeat(50_000);
        let parsed = ApprovalText::parse(&text);
        assert_eq!(parsed.cut_after_part, Some(START_MAX_NAMES));
        assert_eq!(
            parsed.hidden_code_units,
            50_000 - START_MAX_NAMES - END_MAX_NAMES
        );
        assert_eq!(parsed.named_count(), START_MAX_NAMES + END_MAX_NAMES);
    }

    #[test]
    fn b29_b30_keeps_short_text_plain() {
        let parsed = ApprovalText::parse("cargo test");
        assert_eq!(
            parsed.parts,
            vec![ApprovalTextPart::Plain("cargo test".to_string())]
        );
        assert_eq!(parsed.cut_after_part, None);
        assert_eq!(parsed.hidden_code_units, 0);
    }
}
