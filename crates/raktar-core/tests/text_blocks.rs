use raktar_core::{
    TEXT_QUIET_RELEASE_MS, TEXT_STEP_INTERVAL_MS, TextStream, text_step, text_stream_end,
    text_stream_push, text_stream_quiet, text_stream_replace,
};

fn snapshot(stream: TextStream, full_text: &str, now_ms: u64) -> (TextStream, Option<String>) {
    let step = text_stream_replace(stream, full_text, now_ms);
    (step.stream, step.release)
}

fn quiet(stream: TextStream, now_ms: u64) -> (TextStream, Option<String>) {
    let step = text_stream_quiet(stream, now_ms);
    (step.stream, step.release)
}

fn end(stream: TextStream, part: &str, now_ms: u64) -> (TextStream, Option<String>) {
    let step = text_stream_end(stream, part, now_ms);
    (step.stream, step.release)
}

fn push(stream: TextStream, part: &str, now_ms: u64) -> (TextStream, Option<String>) {
    let step = text_stream_push(stream, part, now_ms);
    (step.stream, step.release)
}

fn assert_release(release: Option<String>, expected: Option<&str>) {
    assert_eq!(release.as_deref(), expected);
}

#[test]
// Spec 05 B136 and B137: the step and quiet limits are named constants.
fn b136_b137_limits_have_named_constants() {
    assert_eq!(TEXT_STEP_INTERVAL_MS, 400);
    assert_eq!(TEXT_QUIET_RELEASE_MS, 800);
}

#[test]
// Spec 05 B133 and B134: a blank line ends a block.
fn b134_blank_line_ends_a_block() {
    let (_, release) = snapshot(TextStream::default(), "Red fox.\n\nBlue", 0);
    assert_release(release, Some("Red fox.\n\n"));
}

#[test]
// Spec 05 B133 and B134: the closing code fence line ends a block.
fn b134_closing_code_fence_line_ends_a_block() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "See this:\n\n```\nline 1\n", 0);
    assert_release(release, Some("See this:\n\n"));
    stream = next;
    let (next, release) = snapshot(stream, "See this:\n\n```\nline 1\n\nline 2\n", 500);
    assert_release(release, None);
    stream = next;
    let (_, release) = snapshot(stream, "See this:\n\n```\nline 1\n\nline 2\n```\nDone", 900);
    assert_release(release, Some("See this:\n\n```\nline 1\n\nline 2\n```\n"));
}

#[test]
// Spec 05 B133 and B134: a new list item ends the previous block.
fn b134_new_list_item_ends_previous_block() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "Tasks for today:\n- wash the car\n- buy mi", 0);
    assert_release(release, Some("Tasks for today:\n- wash the car\n"));
    stream = next;
    let (_, release) = snapshot(
        stream,
        "Tasks for today:\n- wash the car\n- buy milk\n- cook",
        500,
    );
    assert_release(
        release,
        Some("Tasks for today:\n- wash the car\n- buy milk\n"),
    );
}

#[test]
// Spec 05 B133 and B134: a heading in the first column ends the previous block.
fn b134_heading_in_first_column_ends_previous_block() {
    let (_, release) = snapshot(TextStream::default(), "Intro text.\n## Plan\nStep", 0);
    assert_release(release, Some("Intro text.\n"));
    let (_, release) = snapshot(TextStream::default(), "Intro.\n  ## Plan\nText", 0);
    assert_release(release, None);
}

#[test]
// Spec 05 B135: a heading and a bold only line wait for the text after them.
fn b135_heading_and_bold_only_lines_wait_for_text_after() {
    for marker in ["## Plan", "**Plan**", "**Plan**:"] {
        let mut stream = TextStream::default();
        let (next, release) = snapshot(stream, &format!("Intro text.\n\n{marker}\n\n"), 0);
        assert_release(release, Some("Intro text.\n\n"));
        stream = next;
        let (next, release) = snapshot(
            stream,
            &format!("Intro text.\n\n{marker}\n\nStep one is easy"),
            500,
        );
        assert_release(release, None);
        stream = next;
        let (_, release) = snapshot(
            stream,
            &format!("Intro text.\n\n{marker}\n\nStep one is easy.\n\nNext"),
            1_000,
        );
        assert_release(
            release,
            Some(format!("Intro text.\n\n{marker}\n\nStep one is easy.\n\n").as_str()),
        );
    }
}

#[test]
// Spec 05 B136: one message gets at most one step in 400 ms.
fn b136_one_step_in_400_ms() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nT", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nTwo.\n\nT", 200);
    assert_release(release, None);
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nTwo.\n\nThree.\n\nF", 399);
    assert_release(release, None);
    stream = next;
    let (_, release) = snapshot(stream, "One.\n\nTwo.\n\nThree.\n\nFo", 400);
    assert_release(release, Some("One.\n\nTwo.\n\nThree.\n\n"));
}

#[test]
// Spec 05 B137: 800 ms without new text shows all held text.
fn b137_quiet_800_ms_shows_all_held_text() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "Red fox.\n\nBlue", 0);
    assert_release(release, Some("Red fox.\n\n"));
    stream = next;
    assert_eq!(stream.quiet_deadline_ms(), Some(800));
    let (next, release) = quiet(stream, 799);
    assert_release(release, None);
    stream = next;
    let (_, release) = quiet(stream, 800);
    assert_release(release, Some("Red fox.\n\nBlue"));
}

#[test]
// Spec 05 B138: the end of the message shows the full text at once.
fn b138_message_end_shows_full_text() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (_, release) = end(stream, " is done", 100);
    assert_release(release, Some("One.\n\nTwo is done"));
}

#[test]
// Spec 05 B139: replacement text waits when it only starts the shown text.
fn b139_replaced_text_and_prefix_wait() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "First answer.\n\nMore", 0);
    assert_release(release, Some("First answer.\n\n"));
    stream = next;
    let (next, release) = snapshot(stream, "Second answer.\n\nMore", 500);
    assert_release(release, Some("Second answer.\n\n"));
    assert_eq!(next.shown_text(), "Second answer.\n\n");

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 800);
    assert_release(release, Some("One.\n\nTwo"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\n", 1_300);
    assert_release(release, None);
    assert_eq!(next.shown_text(), "One.\n\nTwo");
    let (_, release) = quiet(next, 2_100);
    assert_release(release, Some("One.\n\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 800);
    assert_release(release, Some("One.\n\nTwo"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nThree", 1_300);
    assert_release(release, None);
    assert_eq!(next.shown_text(), "One.\n\nTwo");
    let (_, release) = quiet(next, 2_100);
    assert_release(release, Some("One.\n\nThree"));
}

#[test]
// Spec 05 B140: text_step gives the UTF-16 offset when text continues.
fn b140_text_step_gives_utf16_offset_or_none() {
    assert_eq!(text_step("Hel", "Hello"), Some(3));
    assert_eq!(text_step("", "Hello"), Some(0));
    assert_eq!(text_step("Hello", "Hello"), Some(5));
    assert_eq!(text_step("Hello", "Bye"), None);
    assert_eq!(text_step("😀", "😀!"), Some(2));
}

#[test]
// Spec 05 A42 and B133 and B134: the block end messages match the spec.
fn a42_block_ends_match_the_spec() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "See this:\n\n```\nline 1\n", 0);
    assert_release(release, Some("See this:\n\n"));
    stream = next;
    let (next, release) = snapshot(stream, "See this:\n\n```\nline 1\n\nline 2\n", 500);
    assert_release(release, None);
    stream = next;
    let (_, release) = snapshot(stream, "See this:\n\n```\nline 1\n\nline 2\n```\nDone", 900);
    assert_release(release, Some("See this:\n\n```\nline 1\n\nline 2\n```\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "Tasks for today:\n- wash the car\n- buy mi", 0);
    assert_release(release, Some("Tasks for today:\n- wash the car\n"));
    stream = next;
    let (_, release) = snapshot(
        stream,
        "Tasks for today:\n- wash the car\n- buy milk\n- cook",
        500,
    );
    assert_release(
        release,
        Some("Tasks for today:\n- wash the car\n- buy milk\n"),
    );

    let (_, release) = snapshot(TextStream::default(), "Intro text.\n## Plan\nStep", 0);
    assert_release(release, Some("Intro text.\n"));
    let (_, release) = snapshot(TextStream::default(), "Intro.\n  ## Plan\nText", 0);
    assert_release(release, None);
    assert_release(push(TextStream::default(), "Hel", 0).1, None);
}

#[test]
// Spec 05 A43 and B135 to B139: the stream step messages match the spec.
fn a43_stream_steps_match_the_spec() {
    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "Red fox.\n\nBlue", 0);
    assert_release(release, Some("Red fox.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 799);
    assert_release(release, None);
    stream = next;
    let (_, release) = quiet(stream, 800);
    assert_release(release, Some("Red fox.\n\nBlue"));

    for marker in ["## Plan", "**Plan**", "**Plan**:"] {
        let mut stream = TextStream::default();
        let (next, release) = snapshot(stream, &format!("Intro text.\n\n{marker}\n\n"), 0);
        assert_release(release, Some("Intro text.\n\n"));
        stream = next;
        let (next, release) = snapshot(
            stream,
            &format!("Intro text.\n\n{marker}\n\nStep one is easy"),
            500,
        );
        assert_release(release, None);
        stream = next;
        let (_, release) = snapshot(
            stream,
            &format!("Intro text.\n\n{marker}\n\nStep one is easy.\n\nNext"),
            1_000,
        );
        assert_release(
            release,
            Some(format!("Intro text.\n\n{marker}\n\nStep one is easy.\n\n").as_str()),
        );
    }

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nT", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nTwo.\n\nT", 200);
    assert_release(release, None);
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nTwo.\n\nThree.\n\nF", 399);
    assert_release(release, None);
    stream = next;
    let (_, release) = snapshot(stream, "One.\n\nTwo.\n\nThree.\n\nFo", 400);
    assert_release(release, Some("One.\n\nTwo.\n\nThree.\n\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 800);
    assert_release(release, Some("One.\n\nTwo"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nTwo is long", 1_300);
    assert_release(release, None);
    stream = next;
    let (_, release) = snapshot(stream, "One.\n\nTwo is long.\n\nThree", 1_800);
    assert_release(release, Some("One.\n\nTwo is long.\n\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    let (_, release) = end(next, " is done", 100);
    assert_release(release, Some("One.\n\nTwo is done"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "First answer.\n\nMore", 0);
    assert_release(release, Some("First answer.\n\n"));
    let (_, release) = snapshot(next, "Second answer.\n\nMore", 500);
    assert_release(release, Some("Second answer.\n\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 800);
    assert_release(release, Some("One.\n\nTwo"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\n", 1_300);
    assert_release(release, None);
    stream = next;
    let (_, release) = quiet(stream, 2_100);
    assert_release(release, Some("One.\n\n"));

    let mut stream = TextStream::default();
    let (next, release) = snapshot(stream, "One.\n\nTwo", 0);
    assert_release(release, Some("One.\n\n"));
    stream = next;
    let (next, release) = quiet(stream, 800);
    assert_release(release, Some("One.\n\nTwo"));
    stream = next;
    let (next, release) = snapshot(stream, "One.\n\nThree", 1_300);
    assert_release(release, None);
    stream = next;
    let (_, release) = quiet(stream, 2_100);
    assert_release(release, Some("One.\n\nThree"));
}
