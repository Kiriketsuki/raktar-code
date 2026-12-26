use raktar_core::{TextStream, text_stream_end, text_stream_push};

const INTRO: &str = "Intro.\n\n";
const LIST_ITEM: &str = "- first step\n";
const BODY_LINE: &str = "Body text.\n";
const FLUSH_LINE: &str = "\nNext";
const STEP_MS: u64 = 500;
const FIRST_MS: u64 = 0;

fn push(stream: TextStream, part: &str, now_ms: u64) -> (TextStream, Option<String>) {
    let step = text_stream_push(stream, part, now_ms);
    (step.stream, step.release)
}

fn finish(stream: TextStream, now_ms: u64) -> Option<String> {
    text_stream_end(stream, "", now_ms).release
}

fn assert_release(release: Option<String>, expected: Option<&str>) {
    assert_eq!(release.as_deref(), expected);
}

fn check_marker_then_list(marker_line: &str) {
    let prefix = format!("{INTRO}{marker_line}");
    let (stream, release) = push(TextStream::default(), &prefix, FIRST_MS);
    assert_release(release, Some(INTRO));

    let (stream, release) = push(stream, LIST_ITEM, STEP_MS);
    assert_release(release, None);

    let expected = format!("{prefix}{LIST_ITEM}\n");
    let (_, release) = push(stream, FLUSH_LINE, STEP_MS * 2);
    assert_release(release, Some(expected.as_str()));

    let (stream, release) = push(TextStream::default(), marker_line, FIRST_MS);
    assert_release(release, None);
    let (stream, release) = push(stream, LIST_ITEM, STEP_MS);
    assert_release(release, None);
    let full = format!("{marker_line}{LIST_ITEM}");
    assert_release(finish(stream, STEP_MS * 2), Some(full.as_str()));
}

fn check_marker_then_heading(marker_line: &str, next_heading: &str) {
    let prefix = format!("{INTRO}{marker_line}");
    let (stream, release) = push(TextStream::default(), &prefix, FIRST_MS);
    assert_release(release, Some(INTRO));

    let (stream, release) = push(stream, next_heading, STEP_MS);
    assert_release(release, None);

    let (stream, release) = push(stream, "\n", STEP_MS * 2);
    assert_release(release, None);

    let (stream, release) = push(stream, BODY_LINE, STEP_MS * 3);
    assert_release(release, None);

    let expected = format!("{prefix}{next_heading}\n{BODY_LINE}\n");
    let (_, release) = push(stream, FLUSH_LINE, STEP_MS * 4);
    assert_release(release, Some(expected.as_str()));

    let (stream, release) = push(TextStream::default(), marker_line, FIRST_MS);
    assert_release(release, None);
    let (stream, release) = push(stream, next_heading, STEP_MS);
    assert_release(release, None);
    let full = format!("{marker_line}{next_heading}");
    assert_release(finish(stream, STEP_MS * 2), Some(full.as_str()));
}

#[test]
// Spec 05 A43 and B135. A list item after a heading ends no block.
fn spec05_a43_b135_heading_then_list_item_ends_no_block() {
    check_marker_then_list("# Plan\n");
    check_marker_then_list("## Plan\n");
}

#[test]
// Spec 05 A43 and B135. A heading after a heading ends no block.
fn spec05_a43_b135_heading_then_heading_ends_no_block() {
    check_marker_then_heading("## Plan\n", "### Detail\n");
}

#[test]
// Spec 05 A43 and B135. A list item after a bold only line ends no block.
fn spec05_a43_b135_bold_only_then_list_item_ends_no_block() {
    check_marker_then_list("**Plan**\n");
    check_marker_then_list("**Plan**:\n");
}

#[test]
// Spec 05 A43 and B135. A heading after a bold only line ends no block.
fn spec05_a43_b135_bold_only_then_heading_ends_no_block() {
    check_marker_then_heading("**Plan**\n", "## Detail\n");
    check_marker_then_heading("**Plan**:\n", "## Detail\n");
}
