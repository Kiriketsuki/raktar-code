use std::fs;

use agent_client_protocol::v1::schema::{StopReason, ToolCallStatus};

mod support;

use support::{
    ASK_TOOL_ID, Answer, Start, TEST_TIMEOUT, TestFolder, WAIT_TOOL_ID, agent_chunks, agent_text,
    assert_contains_all, command_from_input, fast_args, find_tool_call, find_tool_update,
    folder_args, permission_diff, prompt_ok, run_long_stop_then_wait, run_scenario, run_wait,
    update_text,
};

const LONG_MIN_LINES: usize = 200;
#[tokio::test]
async fn by_hand_answer_streams_the_rich_markdown_text() {
    let folder = TestFolder::new("answer");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &fast_args(&folder),
            folder.path(),
            Start::New,
            &["  AnSwEr  "],
            None,
        ),
    )
    .await
    .expect("answer timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(log.initialize_load_session, Some(true));
    assert_eq!(log.new_session_config_options, Some(0));
    let chunks = agent_chunks(&log);
    assert!(chunks.len() > 1, "the answer must grow in chunks");
    let text = chunks.concat();
    assert_contains_all(
        &text,
        &[
            "**bold**",
            "*slanted*",
            "~~struck~~",
            "`inline code`",
            "\n> ",
            "| --- |",
            "- [x]",
            "- [ ]",
            "```rust",
            "[the example site](https://example.com)",
            "notes.md:3",
        ],
    );
    let unicode_line = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5} \u{1f600}";
    assert!(
        text.lines().any(|line| line == unicode_line),
        "unicode line missing: {text:?}"
    );
}

#[tokio::test]
async fn by_hand_long_streams_at_least_two_hundred_lines() {
    let folder = TestFolder::new("long");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &fast_args(&folder),
            folder.path(),
            Start::New,
            &["long"],
            None,
        ),
    )
    .await
    .expect("long timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    let chunks = agent_chunks(&log);
    assert!(chunks.len() > 1, "the long text must grow in chunks");
    let text = chunks.concat();
    assert!(
        text.lines().count() >= LONG_MIN_LINES,
        "lines: {}",
        text.lines().count()
    );
}

#[tokio::test]
async fn by_hand_ask_runs_echo_after_yes() {
    let folder = TestFolder::new("ask-yes");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["ask"],
            Some(Answer::Allow),
        ),
    )
    .await
    .expect("ask timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(log.permission_requests.len(), 1);
    let input = log.permission_requests[0]
        .tool_call
        .fields
        .raw_input
        .as_ref()
        .expect("request input");
    assert_eq!(command_from_input(input), Some("echo hello"));
    let call = find_tool_call(&log, ASK_TOOL_ID).expect("ask tool call");
    assert_eq!(
        call.raw_input.as_ref().and_then(command_from_input),
        Some("echo hello")
    );
    let update = find_tool_update(&log, ASK_TOOL_ID).expect("ask update");
    assert_eq!(update.fields.status, Some(ToolCallStatus::Completed));
    let output = update_text(update).expect("ask output");
    assert!(output.contains("hello"), "output: {output:?}");
    let text = agent_text(&log);
    assert!(text.contains("You said yes"), "reply: {text:?}");
    assert!(!text.contains("You chose"), "reply: {text:?}");
}

#[tokio::test]
async fn by_hand_ask_runs_nothing_after_no() {
    let folder = TestFolder::new("ask-no");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["ask"],
            Some(Answer::Reject),
        ),
    )
    .await
    .expect("ask timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(log.permission_requests.len(), 1);
    let update = find_tool_update(&log, ASK_TOOL_ID).expect("ask update");
    assert_eq!(update.fields.status, Some(ToolCallStatus::Failed));
    assert!(update_text(update).is_none(), "no output expected");
    let text = agent_text(&log);
    assert!(text.contains("You said no"), "reply: {text:?}");
    assert!(!text.contains("You chose"), "reply: {text:?}");
}

#[tokio::test]
async fn by_hand_file_asks_diff_and_writes_after_yes() {
    let sessions = TestFolder::new("file-yes-sessions");
    let project = TestFolder::new("file-yes-project");
    let notes = project.path().join("notes.md");
    fs::write(&notes, "Existing line.\n").expect("seed notes");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::New,
            &["file"],
            Some(Answer::Allow),
        ),
    )
    .await
    .expect("file timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(log.permission_requests.len(), 1);
    let (path, old_text, new_text) = permission_diff(&log.permission_requests[0]);
    assert_eq!(path, "notes.md");
    assert_eq!(old_text.as_deref(), Some("Existing line.\n"));
    assert_eq!(new_text.lines().count(), 2);
    assert!(new_text.contains("Existing line."));
    assert_eq!(fs::read_to_string(&notes).expect("read notes"), new_text);
    assert!(!sessions.path().join("notes.md").exists());
    assert!(agent_text(&log).contains("Added one line to notes.md."));
}

#[tokio::test]
async fn by_hand_file_changes_nothing_after_no() {
    let sessions = TestFolder::new("file-no-sessions");
    let project = TestFolder::new("file-no-project");
    let notes = project.path().join("notes.md");
    fs::write(&notes, "Existing line.\n").expect("seed notes");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::New,
            &["file"],
            Some(Answer::Reject),
        ),
    )
    .await
    .expect("file timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(log.permission_requests.len(), 1);
    let (path, _, _) = permission_diff(&log.permission_requests[0]);
    assert_eq!(path, "notes.md");
    assert_eq!(
        fs::read_to_string(&notes).expect("read notes"),
        "Existing line.\n"
    );
    assert!(agent_text(&log).contains("No change to notes.md."));
}

#[tokio::test]
async fn by_hand_wait_runs_one_tool_until_the_person_stops() {
    let folder = TestFolder::new("wait");
    let log = tokio::time::timeout(TEST_TIMEOUT, run_wait(&folder))
        .await
        .expect("wait timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::Cancelled);
    let call = find_tool_call(&log, WAIT_TOOL_ID).expect("wait tool call");
    assert_eq!(call.status, ToolCallStatus::InProgress);
}

#[tokio::test]
async fn by_hand_unknown_text_answers_plainly_and_lists_six_words() {
    let folder = TestFolder::new("unknown");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["something else"],
            None,
        ),
    )
    .await
    .expect("unknown timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    let text = agent_text(&log);
    assert!(!text.trim().is_empty());
    assert_contains_all(
        &text,
        &["answer", "long", "ask", "file", "wait", "remember"],
    );
    assert!(
        !text.starts_with('*'),
        "plain answer has no markdown: {text}"
    );
}

#[tokio::test]
async fn by_hand_long_stops_on_cancel_and_next_wait_keeps_waiting() {
    let folder = TestFolder::new("long-stop-then-wait");
    let outcome = tokio::time::timeout(TEST_TIMEOUT, run_long_stop_then_wait(&folder))
        .await
        .expect("long stop then wait timed out");
    assert_eq!(
        prompt_ok(&outcome.log, 0).stop_reason,
        StopReason::Cancelled
    );
    assert!(
        !outcome.long_text.is_empty(),
        "long must stream text before stop"
    );
    assert!(
        outcome.long_text.lines().count() < LONG_MIN_LINES,
        "long must stop in the middle, got {} lines",
        outcome.long_text.lines().count()
    );
    assert!(
        outcome.wait_stayed_open,
        "wait must not end before its own stop"
    );
    assert_eq!(
        prompt_ok(&outcome.log, 1).stop_reason,
        StopReason::Cancelled
    );
}
