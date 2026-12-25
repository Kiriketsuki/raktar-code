//! Visible text of an approval card. Spec 12 B29 to B31 and B34.

use std::fmt;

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

#[derive(Clone, PartialEq, Eq)]
pub enum ApprovalTextPart {
    Plain(String),
    Named(String),
}

impl fmt::Debug for ApprovalTextPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plain(text) => formatter
                .debug_tuple("Plain")
                .field(&crate::local_state::debug_text_len(text))
                .finish(),
            Self::Named(name) => formatter.debug_tuple("Named").field(name).finish(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ApprovalText {
    pub parts: Vec<ApprovalTextPart>,
    pub cut_after_part: Option<usize>,
    pub hidden_code_units: usize,
}

impl fmt::Debug for ApprovalText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApprovalText")
            .field("parts_len", &self.parts.len())
            .field("cut_after_part", &self.cut_after_part)
            .field("hidden_code_units", &self.hidden_code_units)
            .finish()
    }
}

impl ApprovalText {
    pub fn parse(text: &str) -> Self {
        #[cfg(test)]
        note_parse();
        let total_units = utf16_len(text);
        let classifier = CharClassifier::new();
        if total_units <= MAX_UTF16_UNITS && !exceeds_start_names(text, &classifier) {
            return Self {
                parts: parts_for_range(text, 0, text.len(), &classifier),
                cut_after_part: None,
                hidden_code_units: 0,
            };
        }
        cut_text(text, total_units, &classifier)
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

struct CharClassifier {
    categories: icu_properties::CodePointMapDataBorrowed<'static, GeneralCategory>,
    ignorable: icu_properties::CodePointSetDataBorrowed<'static>,
    pictographic: icu_properties::CodePointSetDataBorrowed<'static>,
    modifiers: icu_properties::CodePointSetDataBorrowed<'static>,
}

impl CharClassifier {
    fn new() -> Self {
        Self {
            categories: CodePointMapData::<GeneralCategory>::new(),
            ignorable: CodePointSetData::new::<DefaultIgnorableCodePoint>(),
            pictographic: CodePointSetData::new::<ExtendedPictographic>(),
            modifiers: CodePointSetData::new::<EmojiModifier>(),
        }
    }

    fn is_named_at(&self, text: &str, byte_index: usize, ch: char) -> bool {
        if ch.is_ascii() {
            return is_named_ascii(ch);
        }
        if ch == ZERO_WIDTH_JOINER {
            return !(self.pictograph_before_byte(text, byte_index)
                && self.next_is_pictograph(text, byte_index, ch));
        }
        if ch == VARIATION_SELECTOR_TEXT || ch == VARIATION_SELECTOR_EMOJI {
            return !(self.previous_is_pictograph(text, byte_index)
                || is_keycap_selector_at(text, byte_index, ch));
        }
        self.is_invisible_property(ch)
    }

    fn pictograph_before_byte(&self, text: &str, byte_index: usize) -> bool {
        let Some(before) = text.get(..byte_index) else {
            return false;
        };
        for ch in before.chars().rev() {
            if ch == VARIATION_SELECTOR_EMOJI
                || ch == VARIATION_SELECTOR_TEXT
                || self.modifiers.contains(ch)
            {
                continue;
            }
            return self.pictographic.contains(ch);
        }
        false
    }

    fn previous_is_pictograph(&self, text: &str, byte_index: usize) -> bool {
        text.get(..byte_index)
            .and_then(|before| before.chars().next_back())
            .is_some_and(|ch| self.pictographic.contains(ch))
    }

    fn next_is_pictograph(&self, text: &str, byte_index: usize, ch: char) -> bool {
        let after_index = byte_index.saturating_add(ch.len_utf8());
        text.get(after_index..)
            .and_then(|after| after.chars().next())
            .is_some_and(|next| self.pictographic.contains(next))
    }

    fn is_invisible_property(&self, ch: char) -> bool {
        matches!(
            self.categories.get(ch),
            GeneralCategory::Control
                | GeneralCategory::Format
                | GeneralCategory::LineSeparator
                | GeneralCategory::ParagraphSeparator
        ) || self.ignorable.contains(ch)
    }
}

fn utf16_len(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().map(char::len_utf16).sum()
    }
}

fn is_named_ascii(ch: char) -> bool {
    ch.is_ascii_control() && ch != '\n' && ch != '\t'
}

fn is_keycap_selector_at(text: &str, byte_index: usize, ch: char) -> bool {
    let previous = text
        .get(..byte_index)
        .and_then(|before| before.chars().next_back());
    let after_index = byte_index.saturating_add(ch.len_utf8());
    let next = text
        .get(after_index..)
        .and_then(|after| after.chars().next());
    previous.is_some_and(is_keycap_base) && next == Some(COMBINING_KEYCAP)
}

fn is_keycap_base(ch: char) -> bool {
    matches!(ch, '0'..='9' | '#' | '*')
}

fn name_of(ch: char) -> String {
    match ch {
        '\r' => "\\r".to_string(),
        '\u{0008}' => "\\b".to_string(),
        '\u{001B}' => "\\e".to_string(),
        _ => format!("U+{:04X}", u32::from(ch)),
    }
}

fn exceeds_start_names(text: &str, classifier: &CharClassifier) -> bool {
    let mut named = 0usize;
    for (byte_index, ch) in text.char_indices() {
        if classifier.is_named_at(text, byte_index, ch) {
            named = named.saturating_add(1);
            if named > START_MAX_NAMES {
                return true;
            }
        }
    }
    false
}

struct GraphemeMeasure {
    utf16: usize,
    named: usize,
    oversized: bool,
}

fn measure_grapheme(
    text: &str,
    byte_start: usize,
    grapheme: &str,
    classifier: &CharClassifier,
) -> GraphemeMeasure {
    let mut utf16 = 0usize;
    let mut named = 0usize;
    for (rel, ch) in grapheme.char_indices() {
        utf16 = utf16.saturating_add(ch.len_utf16());
        if classifier.is_named_at(text, byte_start.saturating_add(rel), ch) {
            named = named.saturating_add(1);
        }
        if utf16 > END_UTF16_UNITS || named > END_MAX_NAMES {
            return GraphemeMeasure {
                utf16,
                named,
                oversized: true,
            };
        }
    }
    GraphemeMeasure {
        utf16,
        named,
        oversized: false,
    }
}

struct EndCut {
    byte_start: usize,
    units: usize,
    split_grapheme_start: Option<usize>,
}

fn end_cut_boundary(text: &str, classifier: &CharClassifier) -> EndCut {
    let mut byte_start = text.len();
    let mut units = 0usize;
    let mut named = 0usize;
    for (grapheme_start, grapheme) in text.grapheme_indices(true).rev() {
        let measure = measure_grapheme(text, grapheme_start, grapheme, classifier);
        if measure.oversized {
            let split = take_end_chars(
                text,
                grapheme_start,
                grapheme,
                units,
                named,
                byte_start,
                classifier,
            );
            return EndCut {
                byte_start: split.0,
                units: split.1,
                split_grapheme_start: Some(grapheme_start),
            };
        }
        let next_units = units.saturating_add(measure.utf16);
        let next_named = named.saturating_add(measure.named);
        if next_units > END_UTF16_UNITS || next_named > END_MAX_NAMES {
            break;
        }
        units = next_units;
        named = next_named;
        byte_start = grapheme_start;
    }
    EndCut {
        byte_start,
        units,
        split_grapheme_start: None,
    }
}

fn take_end_chars(
    text: &str,
    grapheme_start: usize,
    grapheme: &str,
    mut units: usize,
    mut named: usize,
    mut byte_start: usize,
    classifier: &CharClassifier,
) -> (usize, usize) {
    for (rel, ch) in grapheme.char_indices().rev() {
        let ch_byte = grapheme_start.saturating_add(rel);
        let ch_named = usize::from(classifier.is_named_at(text, ch_byte, ch));
        let next_units = units.saturating_add(ch.len_utf16());
        let next_named = named.saturating_add(ch_named);
        if next_units > END_UTF16_UNITS || next_named > END_MAX_NAMES {
            break;
        }
        units = next_units;
        named = next_named;
        byte_start = ch_byte;
    }
    (byte_start, units)
}

#[derive(Default)]
struct StartCut {
    byte_end: usize,
    units: usize,
    named: usize,
    prev_byte_end: Option<usize>,
    prev_units: usize,
}

impl StartCut {
    fn try_accept(
        &mut self,
        next_end: usize,
        add_units: usize,
        add_named: usize,
        max_units: usize,
    ) -> bool {
        let next_units = self.units.saturating_add(add_units);
        let next_named = self.named.saturating_add(add_named);
        if next_units > max_units || next_named > START_MAX_NAMES {
            return false;
        }
        self.prev_byte_end = Some(self.byte_end);
        self.prev_units = self.units;
        self.byte_end = next_end;
        self.units = next_units;
        self.named = next_named;
        true
    }
}

fn start_cut_prefix(
    text: &str,
    end_cut: &EndCut,
    max_units: usize,
    classifier: &CharClassifier,
) -> StartCut {
    let mut start = StartCut::default();
    let grapheme_end = end_cut.split_grapheme_start.unwrap_or(end_cut.byte_start);
    let Some(region) = text.get(..grapheme_end) else {
        return start;
    };
    for (grapheme_start, grapheme) in region.grapheme_indices(true) {
        let measure = measure_grapheme(text, grapheme_start, grapheme, classifier);
        if measure.oversized {
            if !take_start_chars(
                text,
                grapheme_start,
                grapheme,
                max_units,
                classifier,
                &mut start,
            ) {
                return start;
            }
            continue;
        }
        let next_end = grapheme_start.saturating_add(grapheme.len());
        if !start.try_accept(next_end, measure.utf16, measure.named, max_units) {
            return start;
        }
    }
    if let Some(tail) = text.get(grapheme_end..end_cut.byte_start) {
        let _ = take_start_chars(text, grapheme_end, tail, max_units, classifier, &mut start);
    }
    start
}

fn take_start_chars(
    text: &str,
    slice_start: usize,
    slice: &str,
    max_units: usize,
    classifier: &CharClassifier,
    start: &mut StartCut,
) -> bool {
    for (rel, ch) in slice.char_indices() {
        let ch_byte = slice_start.saturating_add(rel);
        let ch_named = usize::from(classifier.is_named_at(text, ch_byte, ch));
        let next_end = ch_byte.saturating_add(ch.len_utf8());
        if !start.try_accept(next_end, ch.len_utf16(), ch_named, max_units) {
            return false;
        }
    }
    true
}

fn cut_text(text: &str, total_units: usize, classifier: &CharClassifier) -> ApprovalText {
    let end_cut = end_cut_boundary(text, classifier);
    let max_start_units = MAX_UTF16_UNITS
        .saturating_sub(end_cut.units)
        .min(total_units.saturating_sub(end_cut.units));
    let start_cut = start_cut_prefix(text, &end_cut, max_start_units, classifier);
    let mut start_byte_end = start_cut.byte_end;
    let mut hidden = total_units
        .saturating_sub(start_cut.units)
        .saturating_sub(end_cut.units);
    if hidden == 0
        && let Some(prev_end) = start_cut.prev_byte_end
    {
        start_byte_end = prev_end;
        hidden = total_units
            .saturating_sub(start_cut.prev_units)
            .saturating_sub(end_cut.units);
    }
    let mut parts = parts_for_range(text, 0, start_byte_end, classifier);
    let cut_after_part = parts.len();
    parts.extend(parts_for_range(
        text,
        end_cut.byte_start,
        text.len(),
        classifier,
    ));
    ApprovalText {
        parts,
        cut_after_part: Some(cut_after_part),
        hidden_code_units: hidden,
    }
}

fn parts_for_range(
    text: &str,
    start_byte: usize,
    end_byte: usize,
    classifier: &CharClassifier,
) -> Vec<ApprovalTextPart> {
    let Some(slice) = text.get(start_byte..end_byte) else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    let mut plain_start: Option<usize> = None;
    for (rel, ch) in slice.char_indices() {
        let byte_index = start_byte.saturating_add(rel);
        if classifier.is_named_at(text, byte_index, ch) {
            push_plain_slice(&mut parts, text, plain_start.take(), byte_index);
            parts.push(ApprovalTextPart::Named(name_of(ch)));
        } else if plain_start.is_none() {
            plain_start = Some(byte_index);
        }
    }
    push_plain_slice(&mut parts, text, plain_start, end_byte);
    parts
}

fn push_plain_slice(
    parts: &mut Vec<ApprovalTextPart>,
    text: &str,
    plain_start: Option<usize>,
    plain_end: usize,
) {
    if let Some(start) = plain_start
        && start < plain_end
        && let Some(slice) = text.get(start..plain_end)
    {
        parts.push(ApprovalTextPart::Plain(slice.to_string()));
    }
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

    #[test]
    fn b30_parses_one_mib_ascii_reason_fast_with_exact_cut() {
        const TOTAL_BYTES: usize = 1_048_576;
        const PREFIX_BYTES: usize = MAX_UTF16_UNITS - END_UTF16_UNITS;
        let mut text = String::with_capacity(TOTAL_BYTES);
        text.push_str(&"p".repeat(PREFIX_BYTES));
        text.push_str(&"m".repeat(TOTAL_BYTES - MAX_UTF16_UNITS));
        text.push_str(&"t".repeat(END_UTF16_UNITS));
        assert_eq!(text.len(), TOTAL_BYTES);

        let started = std::time::Instant::now();
        let parsed = ApprovalText::parse(&text);
        let elapsed = started.elapsed();

        assert_eq!(parsed.cut_after_part, Some(1));
        assert_eq!(parsed.hidden_code_units, TOTAL_BYTES - MAX_UTF16_UNITS);
        assert_eq!(parsed.parts.len(), 2);
        assert_eq!(
            parsed.parts.first().map(part_text),
            Some("p".repeat(PREFIX_BYTES))
        );
        assert_eq!(
            parsed.parts.get(1).map(part_text),
            Some("t".repeat(END_UTF16_UNITS))
        );
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "1 MiB ASCII parse took too long: {elapsed:?}"
        );
    }

    #[test]
    fn b31_parses_one_mib_invisible_chars_fast_with_exact_cut() {
        const REPEAT_COUNT: usize = 349_525;
        let text = "\u{200B}".repeat(REPEAT_COUNT);
        assert!(text.len() >= 1_048_575);

        let started = std::time::Instant::now();
        let parsed = ApprovalText::parse(&text);
        let elapsed = started.elapsed();

        assert_eq!(parsed.cut_after_part, Some(START_MAX_NAMES));
        assert_eq!(parsed.named_count(), START_MAX_NAMES + END_MAX_NAMES);
        assert_eq!(
            parsed.hidden_code_units,
            REPEAT_COUNT - START_MAX_NAMES - END_MAX_NAMES
        );
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "1 MiB invisible parse took too long: {elapsed:?}"
        );
    }

    #[test]
    fn b31_zero_hidden_cut_drops_last_start_span() {
        let text = "\u{200B}".repeat(START_MAX_NAMES + 1);
        let parsed = ApprovalText::parse(&text);
        assert_eq!(parsed.cut_after_part, Some(START_MAX_NAMES - END_MAX_NAMES));
        assert_eq!(parsed.hidden_code_units, 1);
        assert_eq!(parsed.named_count(), START_MAX_NAMES);
    }

    #[test]
    fn b30_b31_debug_redacts_agent_text() {
        let parsed = ApprovalText::parse("secret-reason-659");
        let debug = format!("{parsed:?}");
        let parts_debug = format!("{:?}", parsed.parts);
        assert!(!debug.contains("secret-reason-659"));
        assert!(!parts_debug.contains("secret-reason-659"));
        assert!(debug.contains("parts_len"));
        assert!(debug.contains("cut_after_part"));
        assert!(debug.contains("hidden_code_units"));
    }

    #[test]
    fn b31_oversized_start_grapheme_continues_scanning_prefix() {
        let mut text = String::from("a");
        text.push_str(&"\u{200D}".repeat(END_MAX_NAMES + 1));
        text.push_str(&"b".repeat(MAX_UTF16_UNITS));
        let parsed = ApprovalText::parse(&text);
        let prefix_len: usize = parsed
            .parts
            .iter()
            .take(parsed.cut_after_part.unwrap_or(0))
            .map(|part| match part {
                ApprovalTextPart::Plain(plain) => plain.chars().map(char::len_utf16).sum::<usize>(),
                ApprovalTextPart::Named(_) => 1,
            })
            .sum();
        assert_eq!(prefix_len, MAX_UTF16_UNITS - END_UTF16_UNITS);
        assert_eq!(parsed.named_count(), END_MAX_NAMES + 1);
    }
}
