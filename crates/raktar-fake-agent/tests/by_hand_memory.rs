use std::fs;

use agent_client_protocol::ErrorCode;
use agent_client_protocol::v1::schema::StopReason;

mod support;

use support::{
    Start, TEST_TIMEOUT, TestFolder, agent_chunks, agent_text, files_in, folder_args, prompt_ok,
    run_prompt_after_deleting_session, run_scenario, run_wait, user_chunks,
};

const SESSION_LOAD_ERROR_MESSAGE: &str = "by-hand session file not found.";
#[tokio::test]
async fn by_hand_remember_reports_no_earlier_message_in_a_new_conversation() {
    let folder = TestFolder::new("remember-new");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["remember"],
            None,
        ),
    )
    .await
    .expect("remember timed out");
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert!(agent_text(&log).contains("I know no earlier message."));
}

#[tokio::test]
async fn by_hand_remember_names_the_first_message() {
    let folder = TestFolder::new("remember-first");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["First message from the person", "remember"],
            None,
        ),
    )
    .await
    .expect("remember timed out");
    assert_eq!(log.prompt_results.len(), 2);
    assert_eq!(prompt_ok(&log, 0).stop_reason, StopReason::EndTurn);
    assert_eq!(prompt_ok(&log, 1).stop_reason, StopReason::EndTurn);
    let text = agent_text(&log);
    assert!(text.contains("I know this conversation."), "reply: {text}");
    assert!(
        text.contains("First message from the person"),
        "reply: {text}"
    );
}

#[tokio::test]
async fn by_hand_second_start_loads_session_and_knows_first_message() {
    let folder = TestFolder::new("load-second");
    let first = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::New,
            &["The first message of the session"],
            None,
        ),
    )
    .await
    .expect("first start timed out");
    let session_id = first.session_id.clone().expect("session id");
    assert_eq!(prompt_ok(&first, 0).stop_reason, StopReason::EndTurn);
    let second = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::Load(session_id),
            &["remember"],
            None,
        ),
    )
    .await
    .expect("second start timed out");
    assert!(second.load_error.is_none());
    assert_eq!(second.initialize_load_session, Some(true));
    assert_eq!(prompt_ok(&second, 0).stop_reason, StopReason::EndTurn);
    let text = agent_text(&second);
    assert!(text.contains("I know this conversation."), "reply: {text}");
    assert!(
        text.contains("The first message of the session"),
        "reply: {text}"
    );
}

#[tokio::test]
async fn by_hand_load_fails_when_the_session_file_is_deleted() {
    let sessions = TestFolder::new("delete-sessions");
    let project = TestFolder::new("delete-project");
    let first = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::New,
            &["first message"],
            None,
        ),
    )
    .await
    .expect("first start timed out");
    let session_id = first.session_id.clone().expect("session id");
    let session_files = files_in(sessions.path());
    assert_eq!(session_files.len(), 1, "files: {session_files:?}");
    for file in session_files {
        fs::remove_file(file).expect("delete session file");
    }
    let second = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::Load(session_id),
            &[],
            None,
        ),
    )
    .await
    .expect("second start timed out");
    let error = second.load_error.expect("load error");
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
}

#[tokio::test]
async fn by_hand_new_sessions_have_ids_of_their_own() {
    let folder = TestFolder::new("new-ids");
    let first = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(&folder_args(&folder), folder.path(), Start::New, &[], None),
    )
    .await
    .expect("first session timed out");
    let second = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(&folder_args(&folder), folder.path(), Start::New, &[], None),
    )
    .await
    .expect("second session timed out");
    assert_ne!(first.session_id, second.session_id);
    assert_eq!(files_in(folder.path()).len(), 2);
    assert_eq!(first.new_session_config_options, Some(0));
    assert_eq!(first.initialize_load_session, Some(true));
}

#[tokio::test]
async fn by_hand_deleted_folder_does_not_repeat_session_id() {
    let sessions = TestFolder::new("deleted-folder-sessions");
    let project = TestFolder::new("deleted-folder-project");
    let first = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::New,
            &[],
            None,
        ),
    )
    .await
    .expect("first session timed out");
    fs::remove_dir_all(sessions.path()).expect("delete session folder");
    let second = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&sessions),
            project.path(),
            Start::New,
            &[],
            None,
        ),
    )
    .await
    .expect("second session timed out");
    assert_ne!(first.session_id, second.session_id);
    assert_eq!(files_in(sessions.path()).len(), 1);
}

#[tokio::test]
async fn by_hand_plain_prompt_uses_load_error_message_when_session_file_is_missing() {
    let folder = TestFolder::new("plain-load-error");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_prompt_after_deleting_session(&folder, "remember"),
    )
    .await
    .expect("plain prompt timed out");
    assert_eq!(log.prompt_results.len(), 1);
    let error = log.prompt_results[0]
        .as_ref()
        .expect_err("missing session file must fail");
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, SESSION_LOAD_ERROR_MESSAGE);
}

#[tokio::test]
async fn by_hand_file_prompt_uses_load_error_message_when_session_file_is_missing() {
    let folder = TestFolder::new("file-load-error");
    let log = tokio::time::timeout(
        TEST_TIMEOUT,
        run_prompt_after_deleting_session(&folder, "file"),
    )
    .await
    .expect("file prompt timed out");
    assert_eq!(log.prompt_results.len(), 1);
    let error = log.prompt_results[0]
        .as_ref()
        .expect_err("missing session file must fail");
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert_eq!(error.message, SESSION_LOAD_ERROR_MESSAGE);
}

#[tokio::test]
async fn by_hand_wait_saves_agent_text_for_later_load() {
    let folder = TestFolder::new("wait-memory");
    let first = tokio::time::timeout(TEST_TIMEOUT, run_wait(&folder))
        .await
        .expect("wait timed out");
    assert_eq!(prompt_ok(&first, 0).stop_reason, StopReason::Cancelled);
    let session_id = first.session_id.clone().expect("session id");
    let second = tokio::time::timeout(
        TEST_TIMEOUT,
        run_scenario(
            &folder_args(&folder),
            folder.path(),
            Start::Load(session_id),
            &[],
            None,
        ),
    )
    .await
    .expect("reload after wait timed out");
    assert!(second.load_error.is_none());
    assert_eq!(user_chunks(&second), vec!["wait"]);
    assert_eq!(agent_chunks(&second), vec!["Waiting for the stop."]);
}
