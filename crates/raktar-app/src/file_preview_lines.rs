//! Cached line starts and column widths of one File preview text.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

use crate::theme::CODE_TAB_WIDTH;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FilePreviewLines {
    starts: Vec<usize>,
    ends: Vec<usize>,
    longest: Option<usize>,
}

impl FilePreviewLines {
    pub(crate) fn new(contents: &str) -> Self {
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut longest = None;
        let mut longest_width = 0usize;
        let mut start = 0usize;
        for part in contents.split_inclusive('\n') {
            let end = match part.strip_suffix('\n') {
                Some(line) => {
                    let line = line.strip_suffix('\r').unwrap_or(line);
                    start.saturating_add(line.len())
                }
                None => start.saturating_add(part.len()),
            };
            let index = starts.len();
            starts.push(start);
            ends.push(end);
            let line_width = column_width(contents.get(start..end).unwrap_or(""));
            if index == 0 || line_width > longest_width {
                longest = Some(index);
                longest_width = line_width;
            }
            start = start.saturating_add(part.len());
        }
        Self {
            starts,
            ends,
            longest,
        }
    }

    pub(crate) fn line_count(&self) -> usize {
        self.starts.len()
    }

    pub(crate) fn line<'a>(&self, contents: &'a str, index: usize) -> Option<&'a str> {
        let range = self.line_byte_range(index)?;
        contents.get(range)
    }

    pub(crate) fn line_byte_range(&self, index: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(index)?;
        let end = *self.ends.get(index)?;
        Some(start..end)
    }

    pub(crate) fn lines<'a>(&self, contents: &'a str) -> Vec<&'a str> {
        (0..self.line_count())
            .filter_map(|index| self.line(contents, index))
            .collect()
    }

    pub(crate) fn longest_line_index(&self) -> Option<usize> {
        self.longest
    }
}

pub fn column_width(line: &str) -> usize {
    let mut columns = 0usize;
    for character in line.chars() {
        if character == '\t' {
            let remainder = columns % CODE_TAB_WIDTH;
            columns = columns.saturating_add(CODE_TAB_WIDTH - remainder);
        } else {
            let width = UnicodeWidthChar::width(character).unwrap_or(0);
            columns = columns.saturating_add(width);
        }
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q3_line_index_counts_longest_and_slices_lines() {
        let contents = "short\n\nlonger\r\nx\n";
        let lines = FilePreviewLines::new(contents);
        assert_eq!(lines.line_count(), 4);
        assert_eq!(lines.line(contents, 0), Some("short"));
        assert_eq!(lines.line(contents, 1), Some(""));
        assert_eq!(lines.line(contents, 2), Some("longer"));
        assert_eq!(lines.line(contents, 3), Some("x"));
        assert_eq!(lines.line(contents, 4), None);
        assert_eq!(lines.lines(contents), vec!["short", "", "longer", "x"]);
        assert_eq!(lines.longest_line_index(), Some(2));
        let empty = FilePreviewLines::new("");
        assert_eq!(empty.line_count(), 0);
        assert_eq!(empty.longest_line_index(), None);
        let newline = FilePreviewLines::new("\n");
        assert_eq!(newline.line_count(), 1);
        assert_eq!(newline.line("\n", 0), Some(""));
    }

    #[test]
    fn p3_column_width_counts_wide_letters_and_tab_stops() {
        assert_eq!(CODE_TAB_WIDTH, 4);
        assert_eq!(column_width("中a"), 3);
        assert_eq!(column_width("中中"), 4);
        assert_eq!(column_width("a\tb"), 5);
        assert_eq!(column_width("1234\tb"), 9);
        assert_eq!(column_width("中\tb"), 5);
        assert_eq!(column_width("\t"), CODE_TAB_WIDTH);
    }

    #[test]
    fn b2_longest_line_counts_four_column_tabs_from_line_text() {
        let contents = "\ta\n123456";
        let lines = FilePreviewLines::new(contents);
        assert_eq!(column_width("\ta"), 5);
        assert_eq!(lines.longest_line_index(), Some(1));
    }

    #[test]
    fn p3_longest_line_uses_columns_not_bytes() {
        let wide_letters = "中".repeat(100);
        let plain_letters = "a".repeat(210);
        assert!(wide_letters.len() > plain_letters.len());
        assert!(column_width(&wide_letters) < column_width(&plain_letters));
        let contents = format!("{wide_letters}\n{plain_letters}");
        let lines = FilePreviewLines::new(&contents);
        assert_eq!(lines.longest_line_index(), Some(1));
    }
}
