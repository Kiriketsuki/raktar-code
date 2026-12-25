//! Pure text selection model for the read-only file preview. Spec 16 B21.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::file_preview_model::FilePreviewText;

pub const DRAG_SCROLL_MIN_STEP: f32 = 12.0;
pub const DRAG_SCROLL_MAX_STEP: f32 = 96.0;
pub const DRAG_SCROLL_SPEED_SCALE: f32 = 0.5;

const EMPTY_LINE_COUNT: usize = 0;
const LINE_START_BYTE: usize = 0;
const ZERO_SCROLL_DELTA: f32 = 0.0;
const DOUBLE_CLICK_COUNT: usize = 2;
const TRIPLE_CLICK_COUNT: usize = 3;
const WORD_CLASS: u8 = 0;
const SPACE_CLASS: u8 = 1;
const OTHER_CLASS: u8 = 2;
const WORD_UNDERSCORE: char = '_';

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct PreviewPoint {
    pub line: usize,
    pub byte: usize,
}

impl PreviewPoint {
    pub const fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionGranularity {
    #[default]
    Char,
    Word,
    Line,
}

/// Selection endpoints stay in logical line and byte coordinates so wrap changes keep them valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FilePreviewSelection {
    anchor: Option<PreviewPoint>,
    head: Option<PreviewPoint>,
    anchor_span: Option<(PreviewPoint, PreviewPoint)>,
    granularity: SelectionGranularity,
    dragging: bool,
}

impl FilePreviewSelection {
    pub const fn new() -> Self {
        Self {
            anchor: None,
            head: None,
            anchor_span: None,
            granularity: SelectionGranularity::Char,
            dragging: false,
        }
    }

    pub const fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn has_selection(&self) -> bool {
        self.ordered_range().is_some()
    }

    pub fn anchor(&self) -> Option<PreviewPoint> {
        self.anchor
    }

    pub fn head(&self) -> Option<PreviewPoint> {
        self.head
    }

    pub fn ordered_range(&self) -> Option<(PreviewPoint, PreviewPoint)> {
        let anchor = self.anchor?;
        let head = self.head?;
        if anchor == head {
            None
        } else if anchor < head {
            Some((anchor, head))
        } else {
            Some((head, anchor))
        }
    }

    pub fn set_range(
        &mut self,
        anchor: PreviewPoint,
        head: PreviewPoint,
        text: &FilePreviewText,
    ) -> bool {
        if text.line_count() == EMPTY_LINE_COUNT {
            return self.clear();
        }
        let next_anchor = snap_point(text, anchor);
        let next_head = snap_point(text, head);
        let next = Self {
            anchor: Some(next_anchor),
            head: Some(next_head),
            anchor_span: Some((next_anchor, next_anchor)),
            granularity: SelectionGranularity::Char,
            dragging: false,
        };
        self.replace_with(next)
    }

    pub fn begin_click(
        &mut self,
        point: PreviewPoint,
        click_count: usize,
        extend: bool,
        text: &FilePreviewText,
    ) -> bool {
        if text.line_count() == EMPTY_LINE_COUNT {
            return self.clear();
        }
        let snapped = snap_point(text, point);
        let next = if click_count >= TRIPLE_CLICK_COUNT {
            let line_len = text.line(snapped.line).map_or(LINE_START_BYTE, str::len);
            let start = PreviewPoint::new(snapped.line, LINE_START_BYTE);
            let end = PreviewPoint::new(snapped.line, line_len);
            Self::started(start, end, SelectionGranularity::Line)
        } else if click_count == DOUBLE_CLICK_COUNT {
            let line_text = text.line(snapped.line).unwrap_or("");
            let (word_start, word_end) = word_bounds_at(line_text, snapped.byte);
            let start = PreviewPoint::new(snapped.line, word_start);
            let end = PreviewPoint::new(snapped.line, word_end);
            Self::started(start, end, SelectionGranularity::Word)
        } else if extend && let Some(existing) = self.anchor {
            let base = snap_point(text, existing);
            Self {
                anchor: Some(base),
                head: Some(snapped),
                anchor_span: Some((base, base)),
                granularity: SelectionGranularity::Char,
                dragging: true,
            }
        } else {
            Self {
                anchor: Some(snapped),
                head: Some(snapped),
                anchor_span: Some((snapped, snapped)),
                granularity: SelectionGranularity::Char,
                dragging: true,
            }
        };
        self.replace_with(next)
    }

    pub fn drag_to(&mut self, point: PreviewPoint, text: &FilePreviewText) -> bool {
        if !self.dragging || text.line_count() == EMPTY_LINE_COUNT {
            return false;
        }
        let snapped = snap_point(text, point);
        let mut next = *self;
        match self.granularity {
            SelectionGranularity::Char => {
                next.head = Some(snapped);
            }
            SelectionGranularity::Word => {
                let (anchor, head) = self.drag_word_endpoints(snapped, text);
                next.anchor = Some(anchor);
                next.head = Some(head);
            }
            SelectionGranularity::Line => {
                let (anchor, head) = self.drag_line_endpoints(snapped, text);
                next.anchor = Some(anchor);
                next.head = Some(head);
            }
        }
        self.replace_with(next)
    }

    pub fn finish_drag(&mut self) -> bool {
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        true
    }

    pub fn select_all(&mut self, text: &FilePreviewText) -> bool {
        let count = text.line_count();
        if count == EMPTY_LINE_COUNT {
            return self.clear();
        }
        let last_line = count.saturating_sub(1);
        let last_len = text.line(last_line).map_or(LINE_START_BYTE, str::len);
        let start = PreviewPoint::new(LINE_START_BYTE, LINE_START_BYTE);
        let end = PreviewPoint::new(last_line, last_len);
        let next = Self {
            anchor: Some(start),
            head: Some(end),
            anchor_span: Some((start, start)),
            granularity: SelectionGranularity::Char,
            dragging: false,
        };
        self.replace_with(next)
    }

    pub fn clear(&mut self) -> bool {
        self.replace_with(Self::new())
    }

    pub fn clamp_to(&mut self, text: &FilePreviewText) {
        if text.line_count() == EMPTY_LINE_COUNT {
            *self = Self::new();
            return;
        }
        self.dragging = false;
        self.anchor = self.anchor.map(|point| snap_point(text, point));
        self.head = self.head.map(|point| snap_point(text, point));
        self.anchor_span = self
            .anchor_span
            .map(|(start, end)| (snap_point(text, start), snap_point(text, end)));
    }

    pub fn line_range(&self, line_index: usize, text: &FilePreviewText) -> Option<Range<usize>> {
        let (start, end) = self.snapped_ordered_range(text)?;
        if line_index < start.line || line_index > end.line {
            return None;
        }
        let line_len = text.line(line_index)?.len();
        let from = if line_index == start.line {
            start.byte.min(line_len)
        } else {
            LINE_START_BYTE
        };
        let to = if line_index == end.line {
            end.byte.min(line_len)
        } else {
            line_len
        };
        (from < to).then_some(from..to)
    }

    pub fn line_includes_break(&self, line_index: usize, text: &FilePreviewText) -> bool {
        let Some((start, end)) = self.snapped_ordered_range(text) else {
            return false;
        };
        line_index >= start.line && line_index < end.line
    }

    pub fn selected_text(&self, text: &FilePreviewText) -> Option<String> {
        let (start, end) = self.snapped_ordered_range(text)?;
        let start_range = text.line_byte_range(start.line)?;
        let end_range = text.line_byte_range(end.line)?;
        let global_start = start_range
            .start
            .saturating_add(start.byte)
            .min(start_range.end);
        let global_end = end_range.start.saturating_add(end.byte).min(end_range.end);
        text.contents
            .get(global_start..global_end)
            .filter(|slice| !slice.is_empty())
            .map(str::to_string)
    }

    fn started(start: PreviewPoint, end: PreviewPoint, granularity: SelectionGranularity) -> Self {
        Self {
            anchor: Some(start),
            head: Some(end),
            anchor_span: Some((start, end)),
            granularity,
            dragging: true,
        }
    }

    fn replace_with(&mut self, next: Self) -> bool {
        if *self == next {
            return false;
        }
        *self = next;
        true
    }

    fn snapped_ordered_range(
        &self,
        text: &FilePreviewText,
    ) -> Option<(PreviewPoint, PreviewPoint)> {
        let (raw_start, raw_end) = self.ordered_range()?;
        let start = snap_point(text, raw_start);
        let end = snap_point(text, raw_end);
        (start < end).then_some((start, end))
    }

    fn snapped_anchor_span(
        &self,
        text: &FilePreviewText,
        fallback: PreviewPoint,
    ) -> (PreviewPoint, PreviewPoint) {
        let (start, end) = self.anchor_span.unwrap_or((fallback, fallback));
        (snap_point(text, start), snap_point(text, end))
    }

    fn drag_word_endpoints(
        &self,
        snapped: PreviewPoint,
        text: &FilePreviewText,
    ) -> (PreviewPoint, PreviewPoint) {
        let line_text = text.line(snapped.line).unwrap_or("");
        let (raw_start, raw_end) = word_bounds_at(line_text, snapped.byte);
        let word_start = PreviewPoint::new(snapped.line, raw_start);
        let word_end = PreviewPoint::new(snapped.line, raw_end);
        let (base_start, base_end) = self.snapped_anchor_span(text, snapped);
        if word_start < base_start {
            (base_end, word_start)
        } else {
            (base_start, word_end)
        }
    }

    fn drag_line_endpoints(
        &self,
        snapped: PreviewPoint,
        text: &FilePreviewText,
    ) -> (PreviewPoint, PreviewPoint) {
        let line_len = text.line(snapped.line).map_or(LINE_START_BYTE, str::len);
        let line_start = PreviewPoint::new(snapped.line, LINE_START_BYTE);
        let line_end = PreviewPoint::new(snapped.line, line_len);
        let (base_start, base_end) = self.snapped_anchor_span(text, snapped);
        if snapped.line < base_start.line {
            (base_end, line_start)
        } else {
            (base_start, line_end)
        }
    }
}

pub fn snap_point(text: &FilePreviewText, point: PreviewPoint) -> PreviewPoint {
    let count = text.line_count();
    if count == EMPTY_LINE_COUNT {
        return PreviewPoint::default();
    }
    let line_index = point.line.min(count.saturating_sub(1));
    let byte = text.line(line_index).map_or(LINE_START_BYTE, |line| {
        floor_grapheme_boundary(line, point.byte)
    });
    PreviewPoint::new(line_index, byte)
}

pub fn word_bounds_at(line: &str, byte_offset: usize) -> (usize, usize) {
    let Some((run_start, probe_start, probe_class)) = find_word_probe(line, byte_offset) else {
        return (LINE_START_BYTE, LINE_START_BYTE);
    };
    let mut end = probe_start;
    if let Some(tail) = line.get(probe_start..) {
        for (offset, grapheme) in tail.grapheme_indices(true) {
            if grapheme_class(grapheme) != probe_class {
                break;
            }
            end = probe_start
                .saturating_add(offset)
                .saturating_add(grapheme.len());
        }
    }
    (run_start, end)
}

pub fn drag_scroll_delta(pointer_y: f32, viewport_top: f32, viewport_bottom: f32) -> f32 {
    if !pointer_y.is_finite()
        || !viewport_top.is_finite()
        || !viewport_bottom.is_finite()
        || viewport_bottom <= viewport_top
    {
        return ZERO_SCROLL_DELTA;
    }
    if pointer_y < viewport_top {
        let distance = viewport_top - pointer_y;
        -(distance * DRAG_SCROLL_SPEED_SCALE).clamp(DRAG_SCROLL_MIN_STEP, DRAG_SCROLL_MAX_STEP)
    } else if pointer_y > viewport_bottom {
        let distance = pointer_y - viewport_bottom;
        (distance * DRAG_SCROLL_SPEED_SCALE).clamp(DRAG_SCROLL_MIN_STEP, DRAG_SCROLL_MAX_STEP)
    } else {
        ZERO_SCROLL_DELTA
    }
}

fn floor_grapheme_boundary(text: &str, byte_offset: usize) -> usize {
    let mut bytes = LINE_START_BYTE;
    for grapheme in text.graphemes(true) {
        let next = bytes.saturating_add(grapheme.len());
        if next > byte_offset {
            break;
        }
        bytes = next;
    }
    bytes
}

fn char_class(ch: char) -> u8 {
    if ch.is_alphanumeric() || ch == WORD_UNDERSCORE {
        WORD_CLASS
    } else if ch.is_whitespace() {
        SPACE_CLASS
    } else {
        OTHER_CLASS
    }
}

fn grapheme_class(grapheme: &str) -> u8 {
    grapheme.chars().next().map_or(OTHER_CLASS, char_class)
}

fn find_word_probe(line: &str, byte_offset: usize) -> Option<(usize, usize, u8)> {
    if line.is_empty() {
        return None;
    }
    let limit = byte_offset.min(line.len());
    let mut run_start = LINE_START_BYTE;
    let mut run_class = None;
    let mut probe = None;
    for (start, grapheme) in line.grapheme_indices(true) {
        let end = start.saturating_add(grapheme.len());
        let class = grapheme_class(grapheme);
        if Some(class) != run_class {
            run_class = Some(class);
            run_start = start;
        }
        if limit < line.len() && start <= limit && limit < end {
            probe = Some((run_start, start, class));
            break;
        }
        if limit == line.len() {
            probe = Some((run_start, start, class));
        }
    }
    probe
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(contents: &str) -> FilePreviewText {
        FilePreviewText::new(contents.to_string(), contents.len() as u64, false)
    }

    #[test]
    fn b21_a4_16_a4_06_single_line_and_multiline_forward_and_backward_drag() {
        let text = preview("alpha\nbeta\ngamma");
        let mut selection = FilePreviewSelection::new();
        assert!(!selection.has_selection());
        assert!(selection.begin_click(PreviewPoint::new(0, 1), 1, false, &text));
        assert!(selection.is_dragging());
        assert!(selection.drag_to(PreviewPoint::new(0, 4), &text));
        assert_eq!(selection.selected_text(&text).as_deref(), Some("lph"));
        assert!(!selection.drag_to(PreviewPoint::new(0, 4), &text));
        assert!(selection.finish_drag());
        assert!(!selection.finish_drag());
        assert!(!selection.is_dragging());

        assert!(selection.begin_click(PreviewPoint::new(2, 3), 1, false, &text));
        assert!(selection.drag_to(PreviewPoint::new(0, 2), &text));
        assert_eq!(
            selection.ordered_range(),
            Some((PreviewPoint::new(0, 2), PreviewPoint::new(2, 3)))
        );
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("pha\nbeta\ngam")
        );
    }

    #[test]
    fn b21_a4_16_a4_06_preserves_lf_crlf_and_empty_lines() {
        let lf = preview("a\n\nb");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.set_range(PreviewPoint::new(0, 1), PreviewPoint::new(2, 0), &lf));
        assert_eq!(selection.selected_text(&lf).as_deref(), Some("\n\n"));

        let crlf = preview("a\r\n\r\nb");
        assert!(selection.set_range(PreviewPoint::new(0, 0), PreviewPoint::new(2, 1), &crlf));
        assert_eq!(
            selection.selected_text(&crlf).as_deref(),
            Some("a\r\n\r\nb")
        );

        assert!(selection.set_range(PreviewPoint::new(0, 0), PreviewPoint::new(1, 0), &crlf));
        assert_eq!(selection.selected_text(&crlf).as_deref(), Some("a\r\n"));

        let single_line = preview("long text with no embedded breaks");
        assert!(selection.select_all(&single_line));
        assert_eq!(
            selection.selected_text(&single_line).as_deref(),
            Some("long text with no embedded breaks")
        );
    }

    #[test]
    fn b21_a4_16_a4_06_utf8_cjk_emoji_combining_and_snap() {
        let family = "👩‍👩‍👧‍👦";
        let line = format!("你好{family}🚀e\u{0301}z");
        let text = preview(&line);
        let cjk_end = "你好".len();
        let family_end = cjk_end + family.len();
        let rocket_end = family_end + "🚀".len();
        let accented_end = rocket_end + "e\u{0301}".len();

        assert_eq!(
            snap_point(&text, PreviewPoint::new(0, 1)),
            PreviewPoint::new(0, 0)
        );
        assert_eq!(
            snap_point(&text, PreviewPoint::new(0, cjk_end + 3)),
            PreviewPoint::new(0, cjk_end)
        );
        assert_eq!(
            snap_point(&text, PreviewPoint::new(0, family_end + 2)),
            PreviewPoint::new(0, family_end)
        );
        assert_eq!(
            snap_point(&text, PreviewPoint::new(0, rocket_end + 1)),
            PreviewPoint::new(0, rocket_end)
        );

        let mut selection = FilePreviewSelection::new();
        assert!(selection.set_range(
            PreviewPoint::new(0, cjk_end + 4),
            PreviewPoint::new(0, accented_end + 1),
            &text,
        ));
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("👩‍👩‍👧‍👦🚀e\u{0301}z")
        );
    }

    #[test]
    fn b21_a4_16_a4_06_literal_tabs_preserved_in_selection() {
        let text = preview("\tfoo\tbar\n\t\tbaz");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.set_range(PreviewPoint::new(0, 0), PreviewPoint::new(1, 3), &text));
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("\tfoo\tbar\n\t\tb")
        );
    }

    #[test]
    fn b21_a4_16_a4_06_single_click_clears_and_shift_click_extends() {
        let text = preview("one two three");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.begin_click(PreviewPoint::new(0, 2), 1, true, &text));
        assert!(!selection.has_selection());
        assert_eq!(selection.anchor(), Some(PreviewPoint::new(0, 2)));
        assert!(selection.finish_drag());

        assert!(selection.set_range(PreviewPoint::new(0, 0), PreviewPoint::new(0, 7), &text));
        assert!(selection.has_selection());
        assert!(selection.begin_click(PreviewPoint::new(0, 5), 1, false, &text));
        assert!(selection.finish_drag());
        assert!(!selection.has_selection());
        assert_eq!(selection.ordered_range(), None);
        assert_eq!(selection.selected_text(&text), None);

        assert!(selection.begin_click(PreviewPoint::new(0, 10), 1, true, &text));
        assert!(selection.finish_drag());
        assert_eq!(selection.selected_text(&text).as_deref(), Some("wo th"));

        assert!(selection.begin_click(PreviewPoint::new(0, 1), 1, true, &text));
        assert!(selection.finish_drag());
        assert_eq!(selection.selected_text(&text).as_deref(), Some("ne t"));
    }

    #[test]
    fn b21_a4_16_a4_06_double_click_word_bounds_and_drag() {
        assert_eq!(word_bounds_at("foo_bar baz", 4), (0, 7));
        assert_eq!(word_bounds_at("foo_bar baz", 7), (7, 8));
        assert_eq!(word_bounds_at("foo_bar,baz", 7), (7, 8));
        assert_eq!(word_bounds_at("你好 世界", 3), (0, 6));
        assert_eq!(word_bounds_at("a\t\tb", 2), (1, 3));
        assert_eq!(word_bounds_at("", 0), (0, 0));

        let text = preview("one two three");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.begin_click(PreviewPoint::new(0, 5), 2, false, &text));
        assert_eq!(selection.selected_text(&text).as_deref(), Some("two"));

        assert!(selection.drag_to(PreviewPoint::new(0, 10), &text));
        assert_eq!(selection.selected_text(&text).as_deref(), Some("two three"));

        assert!(selection.drag_to(PreviewPoint::new(0, 1), &text));
        assert_eq!(selection.selected_text(&text).as_deref(), Some("one two"));
        assert!(selection.finish_drag());
    }

    #[test]
    fn b21_a4_16_a4_06_triple_click_line_and_drag() {
        let text = preview("first\nsecond\nthird");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.begin_click(PreviewPoint::new(1, 2), 3, false, &text));
        assert_eq!(selection.selected_text(&text).as_deref(), Some("second"));

        assert!(selection.drag_to(PreviewPoint::new(2, 1), &text));
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("second\nthird")
        );

        assert!(selection.drag_to(PreviewPoint::new(0, 3), &text));
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("first\nsecond")
        );
        assert!(selection.finish_drag());
    }

    #[test]
    fn b21_a4_16_a4_06_select_all_clear_and_clamp_to() {
        let text = preview("hello\nworld");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.select_all(&text));
        assert_eq!(
            selection.selected_text(&text).as_deref(),
            Some("hello\nworld")
        );
        assert!(!selection.select_all(&text));

        let shorter = preview("hi");
        selection.clamp_to(&shorter);
        assert_eq!(
            selection.ordered_range(),
            Some((PreviewPoint::new(0, 0), PreviewPoint::new(0, 2)))
        );
        assert_eq!(selection.selected_text(&shorter).as_deref(), Some("hi"));

        let empty = preview("");
        selection.clamp_to(&empty);
        assert_eq!(selection.anchor(), None);
        assert_eq!(selection.head(), None);
        assert!(!selection.has_selection());

        assert!(!selection.select_all(&empty));
        assert!(!selection.begin_click(PreviewPoint::new(0, 0), 1, false, &empty));
        assert!(!selection.clear());
    }

    #[test]
    fn b21_a4_16_a4_06_line_range_and_line_includes_break() {
        let text = preview("abc\nmid\n\ndef\nghi");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.set_range(PreviewPoint::new(0, 1), PreviewPoint::new(3, 2), &text));

        assert_eq!(selection.line_range(0, &text), Some(1..3));
        assert_eq!(selection.line_range(1, &text), Some(0..3));
        assert_eq!(selection.line_range(2, &text), None);
        assert_eq!(selection.line_range(3, &text), Some(0..2));
        assert_eq!(selection.line_range(4, &text), None);

        assert!(selection.line_includes_break(0, &text));
        assert!(selection.line_includes_break(1, &text));
        assert!(selection.line_includes_break(2, &text));
        assert!(!selection.line_includes_break(3, &text));
        assert!(!selection.line_includes_break(4, &text));
    }

    #[test]
    fn b21_a4_16_a4_06_drag_scroll_delta_bounds_and_non_finite() {
        assert_eq!(drag_scroll_delta(100.0, 10.0, 200.0), 0.0);
        assert_eq!(drag_scroll_delta(10.0, 10.0, 200.0), 0.0);
        assert_eq!(drag_scroll_delta(200.0, 10.0, 200.0), 0.0);
        assert_eq!(drag_scroll_delta(9.0, 10.0, 200.0), -DRAG_SCROLL_MIN_STEP);
        assert_eq!(
            drag_scroll_delta(-500.0, 10.0, 200.0),
            -DRAG_SCROLL_MAX_STEP
        );
        assert_eq!(drag_scroll_delta(201.0, 10.0, 200.0), DRAG_SCROLL_MIN_STEP);
        assert_eq!(drag_scroll_delta(900.0, 10.0, 200.0), DRAG_SCROLL_MAX_STEP);
        assert_eq!(drag_scroll_delta(250.0, 10.0, 200.0), 25.0);
        assert_eq!(drag_scroll_delta(f32::NAN, 10.0, 200.0), 0.0);
        assert_eq!(drag_scroll_delta(5.0, f32::INFINITY, 200.0), 0.0);
        assert_eq!(drag_scroll_delta(5.0, 200.0, 10.0), 0.0);
    }

    #[test]
    fn b21_a4_16_a4_06_debug_output_never_contains_file_contents() {
        let text = preview("super-secret-token-value");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.select_all(&text));
        let debug = format!("{selection:?}");
        assert!(!debug.contains("super-secret-token-value"));
        assert!(!debug.contains("secret"));
    }

    #[test]
    fn b21_b72_a4_16_a4_06_clamp_to_ends_active_drag_and_keeps_range() {
        let text = preview("alpha\nbeta\ngamma");
        let mut selection = FilePreviewSelection::new();
        assert!(selection.begin_click(PreviewPoint::new(0, 1), 1, false, &text));
        assert!(selection.drag_to(PreviewPoint::new(1, 3), &text));
        assert!(selection.is_dragging());
        selection.clamp_to(&text);
        assert!(!selection.is_dragging());
        assert_eq!(selection.selected_text(&text).as_deref(), Some("lpha\nbet"));
    }
}
