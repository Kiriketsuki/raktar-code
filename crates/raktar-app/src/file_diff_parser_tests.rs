//! Unit tests for the pure unified patch parser.

use std::sync::Arc;

use raktar_client::{FileChange, FileChangeKind};

use super::*;

fn sample_change(kind: FileChangeKind) -> FileChange {
    FileChange {
        path: "src/app.rs".to_string(),
        previous_path: (kind == FileChangeKind::Renamed).then(|| "src/old.rs".to_string()),
        change_kind: kind,
        added_lines: 0,
        removed_lines: 0,
    }
}

fn expect_hunks(parsed: ParsedPatch) -> ParsedHunks {
    match parsed {
        ParsedPatch::Hunks(hunks) => hunks,
        other => panic!("expected parsed hunks, got {other:?}"),
    }
}

fn side_line(kind: DiffLineKind, number: u32, text: &str) -> Option<DiffSideLine> {
    Some(DiffSideLine {
        kind,
        number: Some(number),
        text: text.to_string(),
    })
}

fn diff_line(
    kind: DiffLineKind,
    old_number: Option<u32>,
    new_number: Option<u32>,
    text: &str,
) -> DiffLine {
    DiffLine {
        kind,
        old_number,
        new_number,
        text: text.to_string(),
    }
}

#[test]
fn b33_parses_hunks_with_line_numbers_and_crlf() {
    let patch = concat!(
        "diff --git a/src/app.rs b/src/app.rs\r\n",
        "index 1111111..2222222 100644\r\n",
        "--- a/src/app.rs\r\n",
        "+++ b/src/app.rs\r\n",
        "@@ -10,3 +10,4 @@ fn run()\r\n",
        " let a = 1;\r\n",
        "-let b = 2;\r\n",
        "+let b = 3;\r\n",
        "+let c = 4;\r\n",
        " let d = 5;\r\n",
    );
    let parsed = expect_hunks(parse_unified_patch(
        patch,
        Some(&sample_change(FileChangeKind::Changed)),
        false,
    ));
    assert_eq!(parsed.hunks.len(), 1);
    assert_eq!(parsed.hunks[0].old_start, 10);
    assert_eq!(parsed.hunks[0].new_start, 10);
    assert_eq!(parsed.hunks[0].header, "@@ -10,3 +10,4 @@ fn run()");
    assert_eq!(
        parsed.hunks[0].lines,
        vec![
            diff_line(DiffLineKind::Context, Some(10), Some(10), "let a = 1;"),
            diff_line(DiffLineKind::Removed, Some(11), None, "let b = 2;"),
            diff_line(DiffLineKind::Added, None, Some(11), "let b = 3;"),
            diff_line(DiffLineKind::Added, None, Some(12), "let c = 4;"),
            diff_line(DiffLineKind::Context, Some(12), Some(13), "let d = 5;"),
        ]
    );
}

#[test]
fn b33_parses_no_newline_marker_and_single_line_defaults() {
    let patch = concat!(
        "@@ -1 +1 @@\n",
        "-old\n",
        "\\ No newline at end of file\n",
        "+new\n",
        "\\ No newline at end of file\n",
    );
    let parsed = expect_hunks(parse_unified_patch(patch, None, false));
    assert_eq!(parsed.unified_rows.len(), 5);
    assert_eq!(
        parsed.unified_rows[2],
        DiffUnifiedRow::Note("No newline at end of file".to_string())
    );
    assert_eq!(
        parsed.unified_rows[4],
        DiffUnifiedRow::Note("No newline at end of file".to_string())
    );
    assert_eq!(parsed.split_rows.len(), 5);
    assert_eq!(
        parsed.split_rows[2],
        DiffSplitRow::Note("No newline at end of file".to_string())
    );
}

#[test]
fn b33_parses_zero_start_for_new_and_deleted_files() {
    let added = "@@ -0,0 +1,2 @@\n+one\n+two\n";
    let parsed = expect_hunks(parse_unified_patch(added, None, false));
    assert_eq!(parsed.hunks[0].lines[0].old_number, None);
    assert_eq!(parsed.hunks[0].lines[0].new_number, Some(1));
    assert_eq!(parsed.hunks[0].lines[1].new_number, Some(2));
    let deleted = "@@ -1,1 +0,0 @@\n-gone\n";
    let parsed = expect_hunks(parse_unified_patch(deleted, None, false));
    assert_eq!(parsed.hunks[0].lines[0].old_number, Some(1));
    assert_eq!(parsed.hunks[0].lines[0].new_number, None);
}

#[test]
fn b33_parses_pure_rename_without_hunks() {
    let patch = concat!(
        "diff --git a/src/old.rs b/src/app.rs\n",
        "similarity index 100%\n",
        "rename from src/old.rs\n",
        "rename to src/app.rs\n",
    );
    let parsed = expect_hunks(parse_unified_patch(
        patch,
        Some(&sample_change(FileChangeKind::Renamed)),
        false,
    ));
    assert!(parsed.hunks.is_empty());
    assert!(parsed.unified_rows.is_empty());
    assert!(parsed.split_rows.is_empty());
    assert_eq!(parsed.longest_unified_index, None);
    assert_eq!(parsed.longest_split_index, None);
    assert_eq!(
        parse_unified_patch(patch, None, false),
        ParsedPatch::Unparsed
    );
}

#[test]
fn b40_e13_detects_binary_notices() {
    let files_notice = concat!(
        "diff --git a/icon.png b/icon.png\n",
        "Binary files a/icon.png and b/icon.png differ\n",
    );
    assert_eq!(
        parse_unified_patch(files_notice, None, false),
        ParsedPatch::Binary("Binary files a/icon.png and b/icon.png differ".to_string())
    );
    let git_notice = "diff --git a/icon.png b/icon.png\nGIT binary patch\nliteral 0\n";
    assert_eq!(
        parse_unified_patch(git_notice, None, false),
        ParsedPatch::Binary("GIT binary patch".to_string())
    );
}

#[test]
fn b39_e12_keeps_partial_hunks_when_truncated() {
    let patch = "@@ -1,5 +1,5 @@\n ctx\n-old\n+new\npartial";
    let parsed = expect_hunks(parse_unified_patch(patch, None, true));
    assert_eq!(parsed.hunks.len(), 1);
    assert_eq!(parsed.hunks[0].lines.len(), 3);
    assert_eq!(
        parse_unified_patch(patch, None, false),
        ParsedPatch::Unparsed
    );
}

#[test]
fn b41_e14_returns_unparsed_for_invalid_patches() {
    assert_eq!(
        parse_unified_patch("garbage text", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(
        parse_unified_patch("@@ -abc +1 @@\n+x\n", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(
        parse_unified_patch("@@ --1 +1 @@\n+x\n", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(
        parse_unified_patch("unexpected line\n@@ -1 +1 @@\n+x\n", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(parse_unified_patch("", None, false), ParsedPatch::Unparsed);
}

#[test]
fn f3_rejects_overflow_lines_even_when_truncated() {
    let overflow_add = "@@ -1,1 +1,1 @@\n-old\n+new\n+extra\n";
    assert_eq!(
        parse_unified_patch(overflow_add, None, true),
        ParsedPatch::Unparsed
    );
    let overflow_ctx = "@@ -1,1 +1,1 @@\n keep\n extra\n";
    assert_eq!(
        parse_unified_patch(overflow_ctx, None, true),
        ParsedPatch::Unparsed
    );
    let overflow_del = "@@ -1,1 +1,1 @@\n-old\n-extra\n";
    assert_eq!(
        parse_unified_patch(overflow_del, None, true),
        ParsedPatch::Unparsed
    );
}

#[test]
fn f3_rejects_incomplete_non_final_hunk_when_truncated() {
    let bad_first = "@@ -1,5 +1,5 @@\n only_one\n@@ -20,1 +20,1 @@\n-a\n+b\n";
    assert_eq!(
        parse_unified_patch(bad_first, None, true),
        ParsedPatch::Unparsed
    );
    let good_first_cut_last = "@@ -1,1 +1,1 @@\n-a\n+b\n@@ -20,5 +20,5 @@\n partial_last\n";
    let parsed = expect_hunks(parse_unified_patch(good_first_cut_last, None, true));
    assert_eq!(parsed.hunks.len(), 2);
}

#[test]
fn f3_rejects_leading_or_malformed_no_newline_marker() {
    let leading = "@@ -1,1 +1,1 @@\n\\ No newline at end of file\n-old\n+new\n";
    assert_eq!(
        parse_unified_patch(leading, None, false),
        ParsedPatch::Unparsed
    );
    let repeated =
        "@@ -1,1 +1,1 @@\n-old\n\\ No newline at end of file\n\\ No newline at end of file\n+new\n";
    assert_eq!(
        parse_unified_patch(repeated, None, false),
        ParsedPatch::Unparsed
    );
    let missing_space = "@@ -1,1 +1,1 @@\n-old\n\\No newline at end of file\n+new\n";
    assert_eq!(
        parse_unified_patch(missing_space, None, false),
        ParsedPatch::Unparsed
    );
}

#[test]
fn f3_rejects_zero_start_with_nonzero_count() {
    assert_eq!(
        parse_unified_patch("@@ -0,1 +1,1 @@\n-old\n+new\n", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(
        parse_unified_patch("@@ -0 +1 @@\n-old\n+new\n", None, false),
        ParsedPatch::Unparsed
    );
    assert_eq!(
        parse_unified_patch("@@ -1,1 +0,1 @@\n-old\n+new\n", None, false),
        ParsedPatch::Unparsed
    );
}

#[test]
fn f7_rejects_non_header_binary_and_nonzero_header_only_patch() {
    let bad_binary = "random error\nBinary files are unsupported\n";
    assert_eq!(
        parse_unified_patch(bad_binary, None, false),
        ParsedPatch::Unparsed
    );
    let header_only = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n";
    let mut nonzero = sample_change(FileChangeKind::Changed);
    nonzero.added_lines = 5;
    assert_eq!(
        parse_unified_patch(header_only, Some(&nonzero), false),
        ParsedPatch::Unparsed
    );
    let truncated = expect_hunks(parse_unified_patch(header_only, Some(&nonzero), true));
    assert!(truncated.hunks.is_empty());
}

#[test]
fn b34_split_layout_pairs_removed_and_added_rows() {
    let patch = concat!(
        "@@ -1,5 +1,5 @@\n",
        " head\n",
        "-r1\n",
        "-r2\n",
        "+a1\n",
        " mid\n",
        "+a2\n",
        " tail\n",
    );
    let parsed = expect_hunks(parse_unified_patch(patch, None, false));
    assert_eq!(parsed.split_rows.len(), 7);
    assert_eq!(
        parsed.split_rows[2],
        DiffSplitRow::Pair {
            left: side_line(DiffLineKind::Removed, 2, "r1"),
            right: side_line(DiffLineKind::Added, 2, "a1"),
        }
    );
    assert_eq!(
        parsed.split_rows[3],
        DiffSplitRow::Pair {
            left: side_line(DiffLineKind::Removed, 3, "r2"),
            right: None,
        }
    );
    assert_eq!(
        parsed.split_rows[5],
        DiffSplitRow::Pair {
            left: None,
            right: side_line(DiffLineKind::Added, 4, "a2"),
        }
    );
}

#[test]
fn f4_row_width_constants_match_theme_geometry() {
    assert_eq!(
        BANNER_HORIZONTAL_CHROME_PX,
        (2.0 * crate::theme::CONTENT_GAP) as usize
    );
    assert_eq!(
        UNIFIED_GUTTER_CHROME_PX,
        (2.0 * crate::theme::DIFF_LINE_NUMBER_WIDTH + crate::theme::DIFF_SIGN_WIDTH) as usize
    );
    assert_eq!(
        SPLIT_RIGHT_GUTTER_CHROME_PX,
        (crate::theme::DIFF_LINE_NUMBER_WIDTH + crate::theme::DIFF_SIGN_WIDTH) as usize
    );
    assert_eq!(
        SPLIT_LEFT_GUTTER_CHROME_PX,
        SPLIT_RIGHT_GUTTER_CHROME_PX + 1
    );
    assert_eq!(
        SPLIT_SIDE_MIN_WIDTH_PX,
        crate::theme::DIFF_SPLIT_SIDE_MIN_WIDTH as usize
    );
}

#[test]
fn f4_longest_row_counts_gutters_padding_and_split_min_width() {
    let split_pair_patch = format!(
        "@@ -1,1 +1,2 @@\n-{}\n+{}\n+{}\n",
        "a".repeat(45),
        "b".repeat(45),
        "c".repeat(80),
    );
    let split_pair = expect_hunks(parse_unified_patch(&split_pair_patch, None, false));
    assert_eq!(split_pair.longest_split_index, Some(2));

    let split_pair_reversed = format!(
        "@@ -1,1 +1,2 @@\n+{}\n-{}\n+{}\n",
        "c".repeat(80),
        "a".repeat(45),
        "b".repeat(45),
    );
    let reversed = expect_hunks(parse_unified_patch(&split_pair_reversed, None, false));
    assert_eq!(reversed.longest_split_index, Some(1));

    let unified_header_patch = format!("@@ -0,0 +1,1 @@ {}\n+{}\n", "h".repeat(56), "c".repeat(70));
    let unified_header = expect_hunks(parse_unified_patch(&unified_header_patch, None, false));
    assert_eq!(unified_header.longest_unified_index, Some(1));

    let split_header_patch = format!("@@ -0,0 +1,1 @@ {}\n+{}\n", "h".repeat(66), "d".repeat(80));
    let split_header = expect_hunks(parse_unified_patch(&split_header_patch, None, false));
    assert_eq!(split_header.longest_split_index, Some(1));
}

#[test]
fn longest_row_uses_column_width_and_first_row_wins_ties() {
    let wide = "中".repeat(10);
    let ascii = "a".repeat(22);
    let patch = format!("@@ -1,3 +1,3 @@\n {wide}\n-\ta\n+{ascii}\n {ascii}\n");
    let parsed = expect_hunks(parse_unified_patch(&patch, None, false));
    assert_eq!(parsed.longest_unified_index, Some(3));
    assert_eq!(parsed.longest_split_index, Some(3));
    let line_a = "x".repeat(20);
    let line_b = "y".repeat(20);
    let tie_patch = format!("@@ -1,2 +1,2 @@\n {line_a}\n {line_b}\n");
    let tie = expect_hunks(parse_unified_patch(&tie_patch, None, false));
    assert_eq!(tie.longest_unified_index, Some(1));
    assert_eq!(tie.longest_split_index, Some(1));
}

#[test]
fn f1_cloning_parsed_hunks_shares_arc_buffers() {
    let patch = "@@ -1,2 +1,2 @@\n-old\n+new\n keep\n";
    let parsed = expect_hunks(parse_unified_patch(patch, None, false));
    let cloned = parsed.clone();
    assert!(Arc::ptr_eq(&parsed.hunks, &cloned.hunks));
    assert!(Arc::ptr_eq(&parsed.unified_rows, &cloned.unified_rows));
    assert!(Arc::ptr_eq(&parsed.split_rows, &cloned.split_rows));
}

#[test]
fn debug_output_redacts_patch_text_and_headers() {
    let patch = "@@ -1,1 +1,1 @@ fn secret_fn()\n-secret_old\n+secret_new\n";
    let parsed = parse_unified_patch(patch, None, false);
    let debug = format!("{parsed:?}");
    assert!(!debug.contains("secret_fn"));
    assert!(!debug.contains("secret_old"));
    assert!(!debug.contains("secret_new"));
    let ParsedPatch::Hunks(hunks) = parsed else {
        panic!("expected hunks");
    };
    assert!(!format!("{:?}", hunks.unified_rows).contains("secret"));
    assert!(!format!("{:?}", hunks.split_rows).contains("secret"));
    let binary = ParsedPatch::Binary("Binary files a/secret.bin and b/secret.bin differ".into());
    assert!(!format!("{binary:?}").contains("secret"));
}
