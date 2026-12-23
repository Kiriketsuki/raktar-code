mod common;

use common::thread_support::*;
use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, THREAD_CREATED_EVENT,
    THREAD_DELETED_EVENT, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, THREAD_STATUS_IDLE,
    THREAD_TITLE_MAX_CHARS, ThreadRecord, WORK_STYLE_NORMAL,
};
use raktar_messages::FromValue;
use raktar_server::command_task::{CommandError, CommandOutcome, CommandSystem, CreateThreadInput};
use raktar_server::thread_parts::{
    HistoryPage, PageToken, ThreadPartsError, ThreadProjection, thread_history_page,
    thread_projection,
};

const INVALID_REQUEST_TAG: &str = "invalid-request";
const UNKNOWN_THREAD_TAG: &str = "unknown-thread";
const UNKNOWN_PROJECT_TAG: &str = "unknown-project";
const THREAD_EXISTS_TAG: &str = "thread-exists";
const UNKNOWN_PROVIDER_TAG: &str = "unknown-provider";
const PROVIDER_DISABLED_TAG: &str = "provider-disabled";
const LATER_TIME: &str = "2027-01-15T09:00:00Z";
const FIXED_UNIX_SECONDS: i64 = 1_800_000_000;
const LATER_UNIX_SECONDS: i64 = 1_800_003_600;

fn assert_created_thread_fields(projection: &ThreadProjection, cursor: i64) {
    assert_eq!(projection.thread.thread_id, "thread-1");
    assert_eq!(projection.thread.project_id, "project-1");
    assert_eq!(projection.thread.title, "First thread");
    assert_eq!(projection.thread.status, THREAD_STATUS_IDLE);
    assert_eq!(projection.thread.provider, LOCAL_PROVIDER_ID);
    assert_eq!(projection.thread.model, MODEL);
    assert_eq!(
        projection.thread.permission_mode,
        PERMISSION_MODE_UNRESTRICTED
    );
    assert_eq!(projection.thread.work_style, WORK_STYLE_NORMAL);
    assert!(!projection.thread.retired);
    assert_eq!(projection.thread.retired_at, None);
    assert_eq!(projection.thread.created_at, FIXED_TIME);
    assert_eq!(projection.thread.updated_at, FIXED_TIME);
    assert_eq!(projection.thread.deleted_at, None);
    assert_eq!(
        projection.position,
        u64::try_from(cursor).expect("cursor positive")
    );
    assert!(projection.runs.is_empty());
    assert!(projection.pending_requests.is_empty());
    assert!(projection.items.is_empty());
    assert!(!projection.has_older_items);
    assert_eq!(projection.older_page_token, None);
}

fn assert_retire_event(home: &TempHome, created_title: &str) -> ThreadRecord {
    let events = stored_events(home);
    let event = events.last().expect("retired event");
    assert_eq!(event.event_type, THREAD_RETIRED_EVENT);
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 2);
    let record = ThreadRecord::from_value(event.payload.clone()).expect("retired payload");
    assert!(record.retired);
    assert_eq!(record.retired_at.as_deref(), Some(FIXED_TIME));
    assert_eq!(record.created_at, FIXED_TIME);
    assert_eq!(record.updated_at, FIXED_TIME);
    assert_eq!(record.title, created_title);
    record
}

async fn projection_of(system: &CommandSystem, thread_id: &str) -> Option<ThreadProjection> {
    let store = system.store_handle();
    tokio::time::timeout(WAIT_TIMEOUT, thread_projection(&store, thread_id))
        .await
        .expect("projection timeout")
        .expect("projection result")
}

async fn history_page(
    system: &CommandSystem,
    thread_id: &str,
    token: &PageToken,
) -> Result<HistoryPage, ThreadPartsError> {
    let store = system.store_handle();
    tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(&store, thread_id, Some(token)),
    )
    .await
    .expect("history timeout")
}

#[tokio::test]
async fn a1_create_thread_returns_idle_projection_and_stored_record() {
    let (home, mut system, handle, _) = setup_ready("thread-a1").await;
    let reply = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "  First thread  ",
    )
    .await;
    assert!(!reply.repeat);
    let (thread_id, projection, cursor) = accepted_create(&reply);
    assert_eq!(thread_id, "thread-1");
    assert_created_thread_fields(projection, cursor);
    let stored = projection_of(&system, "thread-1")
        .await
        .expect("known thread");
    assert_eq!(stored, *projection);
    let events = stored_events(&home);
    let last = events.last().expect("stored event");
    assert_eq!(last.event_type, THREAD_CREATED_EVENT);
    assert_eq!(last.stream, "thread:thread-1");
    assert_eq!(last.stream_position, 1);
    assert_eq!(last.occurred_at, FIXED_TIME);
    let record = ThreadRecord::from_value(last.payload.clone()).expect("thread payload");
    assert_eq!(record, projection.thread);
    assert_eq!(
        thread_rows(&home),
        vec![("thread-1".to_string(), projection.thread.clone())]
    );
    let generated = create_thread(&handle, "cmd-generated", None, "project-1", "Generated").await;
    let (generated_id, generated_projection, _) = accepted_create(&generated);
    assert!(!generated_id.is_empty());
    assert!(generated_id.len() <= 256);
    assert_ne!(generated_id, "thread-1");
    assert_eq!(generated_projection.thread.thread_id, generated_id);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a1_e1_create_thread_rejects_unknown_project() {
    let (home, mut system, handle, _) = setup_ready("thread-e1").await;
    let reply = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "missing-project",
        "Title",
    )
    .await;
    let (tag, message, cursor) = rejected_create(&reply);
    assert_eq!(tag, UNKNOWN_PROJECT_TAG);
    assert!(!message.is_empty());
    assert_eq!(cursor, 0);
    assert_eq!(active_project_count(&home), 1);
    assert!(thread_rows(&home).is_empty());
    assert!(
        stored_event_types(&home)
            .iter()
            .all(|kind| kind != THREAD_CREATED_EVENT)
    );
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a1_e2_create_thread_rejects_existing_thread_id() {
    let (home, mut system, handle, _) = setup_ready("thread-e2").await;
    let first = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, first_projection, first_cursor) = accepted_create(&first);
    let events_before = stored_event_types(&home);
    let reply = create_thread(
        &handle,
        "cmd-create-again",
        Some("thread-1"),
        "project-1",
        "Second",
    )
    .await;
    let (tag, _, cursor) = rejected_create(&reply);
    assert_eq!(tag, THREAD_EXISTS_TAG);
    assert_eq!(cursor, first_cursor);
    assert_eq!(stored_event_types(&home), events_before);
    let rows = thread_rows(&home);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, first_projection.thread);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a1_e3_create_thread_rejects_unknown_and_disabled_provider() {
    let (home, mut system, handle, _) = setup_ready("thread-e3").await;
    let unknown = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-unknown-provider",
            thread_id: Some("thread-1"),
            project_id: "project-1",
            title: "Title",
            provider: "missing-provider",
            model: MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        }),
    )
    .await
    .expect("create timeout")
    .expect("create result");
    let (tag, _, _) = rejected_create(&unknown);
    assert_eq!(tag, UNKNOWN_PROVIDER_TAG);
    seed_provider(
        &handle,
        "cmd-provider-disabled",
        ProviderCheckResult::Disabled,
    )
    .await;
    let events_before = stored_event_types(&home);
    let disabled = create_thread(
        &handle,
        "cmd-disabled",
        Some("thread-1"),
        "project-1",
        "Title",
    )
    .await;
    let (tag, _, _) = rejected_create(&disabled);
    assert_eq!(tag, PROVIDER_DISABLED_TAG);
    assert_eq!(stored_event_types(&home), events_before);
    assert!(thread_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a1_e4_create_thread_rejects_blank_title() {
    let (home, mut system, handle, _) = setup_ready("thread-e4").await;
    let reply = create_thread(&handle, "cmd-blank", Some("thread-1"), "project-1", "   ").await;
    let (tag, message, cursor) = rejected_create(&reply);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    assert!(!message.is_empty());
    assert_eq!(cursor, 0);
    assert!(thread_rows(&home).is_empty());
    assert!(
        stored_event_types(&home)
            .iter()
            .all(|kind| kind != THREAD_CREATED_EVENT)
    );
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a8_e14_retire_thread_sets_fields_and_stays_readable() {
    let (home, mut system, handle, _) = setup_ready("thread-a8").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, created_projection, created_cursor) = accepted_create(&created);
    let retired = retire_thread(&handle, "cmd-retire", "thread-1").await;
    let retired_cursor = accepted_cursor(&retired);
    assert!(retired_cursor > created_cursor);
    assert!(!retired.repeat);
    let record = assert_retire_event(&home, &created_projection.thread.title);
    let projection = projection_of(&system, "thread-1")
        .await
        .expect("retired readable");
    assert_eq!(projection.thread, record);
    assert_eq!(
        projection.position,
        u64::try_from(retired_cursor).expect("cursor positive")
    );
    let token = PageToken::from_ordinal(0);
    let history = history_page(&system, "thread-1", &token)
        .await
        .expect("history result");
    assert!(history.items.is_empty());
    assert!(!history.has_older_items);
    assert_eq!(history.next_cursor, None);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a8_e14_repeat_retire_keeps_retired_time() {
    let (home, mut system, handle, _) = setup_ready("thread-a8-repeat").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, _, _) = accepted_create(&created);
    let retired = retire_thread(&handle, "cmd-retire", "thread-1").await;
    let retired_cursor = accepted_cursor(&retired);
    let repeated = retire_thread(&handle, "cmd-retire", "thread-1").await;
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, retired.outcome);
    let event_count = stored_event_types(&home).len();
    let again = retire_thread(&handle, "cmd-retire-again", "thread-1").await;
    assert!(!again.repeat);
    assert_eq!(accepted_cursor(&again), retired_cursor);
    assert_eq!(stored_event_types(&home).len(), event_count);
    let projection = projection_of(&system, "thread-1")
        .await
        .expect("still readable");
    assert_eq!(projection.thread.retired_at.as_deref(), Some(FIXED_TIME));
    assert!(thread_rows(&home).iter().any(|(key, row)| {
        key == "thread-1" && row.retired && row.retired_at.as_deref() == Some(FIXED_TIME)
    }));
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a10_e17_repeat_create_and_rename_keep_stored_result() {
    let (home, mut system, handle, _) = setup_ready("thread-a10-create").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let event_count = stored_event_types(&home).len();
    let repeated_create = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "Changed",
    )
    .await;
    assert!(repeated_create.repeat);
    let (_, original_projection, original_cursor) = accepted_create(&created);
    let (_, repeated_projection, repeated_cursor) = accepted_create(&repeated_create);
    assert_eq!(repeated_projection, original_projection);
    assert_eq!(repeated_cursor, original_cursor);
    assert_eq!(stored_event_types(&home).len(), event_count);
    assert_eq!(thread_rows(&home)[0].1.title, "First");
    let renamed = rename_thread(&handle, "cmd-rename", "thread-1", "Renamed").await;
    let renamed_cursor = accepted_cursor(&renamed);
    let event_count = stored_event_types(&home).len();
    let repeated_rename = rename_thread(&handle, "cmd-rename", "thread-1", "Other").await;
    assert!(repeated_rename.repeat);
    assert_eq!(accepted_cursor(&repeated_rename), renamed_cursor);
    assert_eq!(stored_event_types(&home).len(), event_count);
    assert_eq!(thread_rows(&home)[0].1.title, "Renamed");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a10_e17_repeat_delete_and_conflict_keep_stored_result() {
    let (home, mut system, handle, _) = setup_ready("thread-a10-delete").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, _, _) = accepted_create(&created);
    let deleted = delete_thread(&handle, "cmd-delete", "thread-1").await;
    let deleted_cursor = accepted_cursor(&deleted);
    let event_count = stored_event_types(&home).len();
    let repeated_delete = delete_thread(&handle, "cmd-delete", "thread-1").await;
    assert!(repeated_delete.repeat);
    assert_eq!(accepted_cursor(&repeated_delete), deleted_cursor);
    assert_eq!(stored_event_types(&home).len(), event_count);
    let other = create_thread(
        &handle,
        "cmd-create-2",
        Some("thread-2"),
        "project-1",
        "Second",
    )
    .await;
    assert!(!other.repeat);
    let conflict = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread("cmd-create", "thread-2", "Conflict"),
    )
    .await
    .expect("conflict timeout");
    assert!(matches!(conflict, Err(CommandError::Conflict)));
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a10_e17_repeat_create_without_id_returns_stored_result() {
    let (home, mut system, handle, _) = setup_ready("thread-a10-derived").await;
    let first = create_thread(&handle, "cmd-derived", None, "project-1", "First").await;
    let (thread_id, projection, cursor) = accepted_create(&first);
    assert!(!first.repeat);
    let events_before = stored_event_types(&home).len();
    let rows_before = thread_rows(&home);
    let repeated = create_thread(&handle, "cmd-derived", None, "project-1", "Changed").await;
    assert!(repeated.repeat);
    let (repeated_id, repeated_projection, repeated_cursor) = accepted_create(&repeated);
    assert_eq!(repeated_id, thread_id);
    assert_eq!(repeated_projection, projection);
    assert_eq!(repeated_cursor, cursor);
    assert_eq!(stored_event_types(&home).len(), events_before);
    assert_eq!(thread_rows(&home), rows_before);
    assert_eq!(rows_before.len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a10_e17_repeat_rejected_create_without_id_returns_stored_rejection() {
    let (home, mut system, handle, _) = setup_ready("thread-a10-rejected").await;
    let first = create_thread(&handle, "cmd-rejected", None, "missing-project", "Title").await;
    assert!(!first.repeat);
    let first_rejection = rejected_create(&first);
    assert_eq!(first_rejection.0, UNKNOWN_PROJECT_TAG);
    assert_eq!(first_rejection.2, 0);
    let events_before = stored_event_types(&home);
    let repeated = create_thread(&handle, "cmd-rejected", None, "missing-project", "Other").await;
    assert!(repeated.repeat);
    assert_eq!(rejected_create(&repeated), first_rejection);
    assert_eq!(stored_event_types(&home), events_before);
    assert!(thread_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e3_rename_thread_rejects_blank_and_long_title() {
    let (home, mut system, handle, _) = setup_ready("thread-e3-rename").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, _, _) = accepted_create(&created);
    let events_before = stored_event_types(&home);
    for (command_id, title) in [
        ("cmd-blank", "   ".to_string()),
        ("cmd-long", "a".repeat(THREAD_TITLE_MAX_CHARS + 1)),
    ] {
        let reply = tokio::time::timeout(
            WAIT_TIMEOUT,
            handle.rename_thread(command_id, "thread-1", &title),
        )
        .await
        .expect("rename timeout")
        .expect("rename result");
        let (tag, message, _) = rejected_reply(&reply);
        assert_eq!(tag, INVALID_REQUEST_TAG);
        assert!(!message.is_empty());
    }
    assert_eq!(stored_event_types(&home), events_before);
    assert_eq!(thread_rows(&home)[0].1.title, "First");
    let title_at_limit = "a".repeat(THREAD_TITLE_MAX_CHARS);
    let accepted = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread("cmd-ok", "thread-1", &title_at_limit),
    )
    .await
    .expect("rename timeout")
    .expect("rename result");
    assert!(matches!(accepted.outcome, CommandOutcome::Accepted { .. }));
    assert_eq!(thread_rows(&home)[0].1.title, title_at_limit);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e5_rename_thread_rejects_unknown_and_deleted_thread() {
    let (home, mut system, handle, _) = setup_ready("thread-e5").await;
    let unknown = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread("cmd-unknown", "missing", "Title"),
    )
    .await
    .expect("rename timeout")
    .expect("rename result");
    let (tag, _, _) = rejected_reply(&unknown);
    assert_eq!(tag, UNKNOWN_THREAD_TAG);
    assert!(thread_rows(&home).is_empty());
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, _, _) = accepted_create(&created);
    let delete = tokio::time::timeout(WAIT_TIMEOUT, handle.delete_thread("cmd-delete", "thread-1"))
        .await
        .expect("delete timeout")
        .expect("delete result");
    assert!(matches!(delete.outcome, CommandOutcome::Accepted { .. }));
    let events_before = stored_event_types(&home);
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread("cmd-deleted", "thread-1", "Renamed"),
    )
    .await
    .expect("rename timeout")
    .expect("rename result");
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, UNKNOWN_THREAD_TAG);
    assert_eq!(stored_event_types(&home), events_before);
    assert_eq!(thread_rows(&home)[0].1.title, "First");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b22_rename_thread_updates_title_during_active_and_retired_state() {
    let (home, mut system, handle, _) = setup_ready("thread-b22").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, created_projection, created_cursor) = accepted_create(&created);
    let renamed = rename_thread(&handle, "cmd-rename", "thread-1", "  Renamed  ").await;
    let cursor = accepted_cursor(&renamed);
    assert!(cursor > created_cursor);
    let events = stored_events(&home);
    let event = events.last().expect("rename event");
    assert_eq!(event.event_type, THREAD_RENAMED_EVENT);
    assert_eq!(event.stream_position, 2);
    let record = ThreadRecord::from_value(event.payload.clone()).expect("rename payload");
    assert_eq!(record.title, "Renamed");
    assert_eq!(record.created_at, created_projection.thread.created_at);
    assert_eq!(record.updated_at, FIXED_TIME);
    let retired = retire_thread(&handle, "cmd-retire", "thread-1").await;
    assert!(matches!(retired.outcome, CommandOutcome::Accepted { .. }));
    let retired_rename = rename_thread(&handle, "cmd-rename-2", "thread-1", "After retire").await;
    assert!(matches!(
        retired_rename.outcome,
        CommandOutcome::Accepted { .. }
    ));
    let rows = thread_rows(&home);
    assert_eq!(rows[0].1.title, "After retire");
    assert!(rows[0].1.retired);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b26_delete_thread_sets_deleted_time_and_hides_projection() {
    let (home, mut system, handle, _) = setup_ready("thread-b26-delete").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, created_projection, created_cursor) = accepted_create(&created);
    let deleted = delete_thread(&handle, "cmd-delete", "thread-1").await;
    let cursor = accepted_cursor(&deleted);
    assert!(cursor > created_cursor);
    let events = stored_events(&home);
    let event = events.last().expect("delete event");
    assert_eq!(event.event_type, THREAD_DELETED_EVENT);
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 2);
    let record = ThreadRecord::from_value(event.payload.clone()).expect("delete payload");
    assert_eq!(record.deleted_at.as_deref(), Some(FIXED_TIME));
    assert_eq!(record.updated_at, FIXED_TIME);
    assert_eq!(record.title, created_projection.thread.title);
    let projection = projection_of(&system, "thread-1").await;
    assert!(projection.is_none());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b26_deleted_thread_history_and_commands_fail() {
    let clock = MutableClock::new(FIXED_TIME, FIXED_UNIX_SECONDS);
    let (home, mut system, handle, _) =
        setup_ready_with_clock("thread-b26-hidden", clock.clone()).await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    let (_, _, _) = accepted_create(&created);
    let deleted = delete_thread(&handle, "cmd-delete", "thread-1").await;
    assert!(matches!(deleted.outcome, CommandOutcome::Accepted { .. }));
    let token = PageToken::from_ordinal(0);
    let unknown = history_page(&system, "thread-1", &token).await;
    assert!(matches!(unknown, Err(ThreadPartsError::UnknownThread)));
    let events_before = stored_event_types(&home);
    let rename = rename_thread(&handle, "cmd-rename", "thread-1", "Renamed").await;
    assert_eq!(rejected_reply(&rename).0, UNKNOWN_THREAD_TAG);
    let retire = retire_thread(&handle, "cmd-retire", "thread-1").await;
    assert_eq!(rejected_reply(&retire).0, UNKNOWN_THREAD_TAG);
    clock.set(LATER_TIME, LATER_UNIX_SECONDS);
    let delete_again = delete_thread(&handle, "cmd-delete-2", "thread-1").await;
    assert!(matches!(
        delete_again.outcome,
        CommandOutcome::Accepted { .. }
    ));
    let mut expected_types = events_before;
    expected_types.push(THREAD_DELETED_EVENT.to_string());
    assert_eq!(stored_event_types(&home), expected_types);
    let events_after = stored_events(&home);
    let last = events_after.last().expect("second delete event");
    let record = ThreadRecord::from_value(last.payload.clone()).expect("delete payload");
    assert_eq!(record.deleted_at.as_deref(), Some(FIXED_TIME));
    assert_eq!(record.updated_at, LATER_TIME);
    assert_eq!(
        thread_rows(&home)[0].1.deleted_at.as_deref(),
        Some(FIXED_TIME)
    );
    assert_eq!(thread_rows(&home)[0].1.updated_at, LATER_TIME);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn thread_parts_history_page_rejects_invalid_token_and_unknown_thread() {
    let (_home, mut system, handle, _) = setup_ready("thread-parts").await;
    let store = system.store_handle();
    let missing = tokio::time::timeout(WAIT_TIMEOUT, thread_projection(&store, "missing"))
        .await
        .expect("projection timeout")
        .expect("projection result");
    assert!(missing.is_none());
    let unknown = tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(&store, "missing", Some(&PageToken::from_ordinal(0))),
    )
    .await
    .expect("history timeout");
    assert!(matches!(unknown, Err(ThreadPartsError::UnknownThread)));
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    assert!(!created.repeat);
    let invalid = PageToken::from_text("not-a-token").expect_err("invalid token");
    assert!(matches!(invalid, ThreadPartsError::InvalidPageToken));
    let token = PageToken::from_text("0").expect("valid token");
    let page = tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(&store, "thread-1", Some(&token)),
    )
    .await
    .expect("history timeout")
    .expect("history result");
    assert!(page.items.is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e14_b36_history_page_rejects_cursor_above_i64_max() {
    let (_home, mut system, handle, _) = setup_ready("thread-parts-cursor").await;
    let created = create_thread(
        &handle,
        "cmd-create",
        Some("thread-1"),
        "project-1",
        "First",
    )
    .await;
    assert!(!created.repeat);
    let store = system.store_handle();
    let token = PageToken::from_ordinal(u64::MAX);
    let result = tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_history_page(&store, "thread-1", Some(&token)),
    )
    .await
    .expect("history timeout");
    assert!(matches!(result, Err(ThreadPartsError::InvalidPageToken)));
    drop(handle);
    system.shutdown().await;
}
