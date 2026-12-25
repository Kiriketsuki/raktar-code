use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ATTEMPT_CREATED_EVENT, Command, CreateProject, CreateThread,
    DecisionState, DeleteThread, DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, QueuedAction, RUN_CREATED_EVENT, RecordProviderCheck, STEER_ACTION_KIND,
    SendMessage, StartTurnIds, WORK_STYLE_NORMAL, apply, decide, decide_send_message,
    decode_steer_turn_ids, record_provider_check,
};
use raktar_messages::{
    ActionStatus, FailureItem, ReadModelChange as MessageReadModelChange, Value,
};
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};

use crate::command_task::CommandSystem;
use crate::identity::load_or_create_environment_identity;
use crate::store_task::StoreHandle;
use crate::turn_start::unreadable_reason;

use super::turn_executor::{
    ProviderSlot, StartResolveFailure, TURN_START_INPUTS_INVALID_TAG, TurnActionExecutor,
    extract_run_and_attempt_ids, resolve_start_action, unreadable_failure,
};

const PROJECT_ID: &str = "proj-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-1";
const ATTEMPT_ID: &str = "attempt-1";
const MESSAGE_ID: &str = "msg-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const TEST_UNIX_SECONDS: i64 = 1_798_761_600;
const TEST_UNIX_MILLIS: i64 = 1_798_761_600_000;

fn apply_all(mut state: DecisionState, events: &[raktar_messages::Event]) -> DecisionState {
    for event in events {
        state = apply(state, event).expect("apply event");
    }
    state
}

fn seeded_project_state() -> DecisionState {
    let state = DecisionState::default();
    let provider = record_provider_check(
        &state,
        &RecordProviderCheck {
            command_id: "cmd-prov".to_string(),
            event_id: "evt-prov".to_string(),
            stream: "environment:env-1".to_string(),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        },
    )
    .expect("provider check");
    let state = apply_all(state, &[provider.event]);
    let project = decide(
        &state,
        &Command::CreateProject(CreateProject {
            command_id: "cmd-proj".to_string(),
            event_id: "evt-proj".to_string(),
            stream: "environment:env-1".to_string(),
            occurred_at: TIME.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: "/work/project".to_string(),
        }),
    )
    .expect("create project");
    apply_all(state, &project.events)
}

fn seeded_thread_state() -> DecisionState {
    let state = seeded_project_state();
    let thread = decide(
        &state,
        &Command::CreateThread(CreateThread {
            command_id: "cmd-thread".to_string(),
            event_id: "evt-thread".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread".to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "default".to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
        }),
    )
    .expect("create thread");
    apply_all(state, &thread.events)
}

fn seeded_state_and_send() -> (DecisionState, raktar_core::RunDecision) {
    let state = seeded_thread_state();
    let send = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send".to_string(),
            event_id: "evt-send".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            message_id: MESSAGE_ID.to_string(),
            text: "Hello".to_string(),
            delivery: DeliveryChoice::Automatic,
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("send message");
    (apply_all(state, &send.events), send)
}

fn message_read_model_change(send: &raktar_core::RunDecision) -> ReadModelChange {
    send.read_model_changes
        .iter()
        .find_map(|change| match change {
            MessageReadModelChange::Put {
                kind,
                key,
                record_text,
                thread_id,
                place,
            } if kind == ACTIVITY_ITEM_RECORD_KIND && key == MESSAGE_ID => {
                Some(ReadModelChange::Put {
                    kind: kind.clone(),
                    key: key.clone(),
                    record_text: record_text.clone(),
                    thread_id: thread_id.clone(),
                    place: (*place).map(|value| value as i64),
                })
            }
            _ => None,
        })
        .expect("message read model change")
}

fn queued_start_action(send: &raktar_core::RunDecision) -> QueuedAction {
    let request = &send.queued_actions[0];
    QueuedAction {
        action_id: request.action_id.clone(),
        command_id: "cmd-send".to_string(),
        thread_id: request.thread_id.clone(),
        kind: request.kind.clone(),
        request_body: request.request_body.clone(),
        status: ActionStatus::Running,
        attempt_count: 1,
        available_at_ms: TEST_UNIX_MILLIS,
        owner: Some("worker-1".to_string()),
        created_at_ms: TEST_UNIX_MILLIS,
        updated_at_ms: TEST_UNIX_MILLIS,
        completed_at_ms: None,
        last_error: None,
    }
}

fn queued_steer_action(request_body: Value) -> QueuedAction {
    QueuedAction {
        action_id: "action-steer-1".to_string(),
        command_id: "cmd-steer".to_string(),
        thread_id: THREAD_ID.to_string(),
        kind: STEER_ACTION_KIND.to_string(),
        request_body,
        status: ActionStatus::Running,
        attempt_count: 1,
        available_at_ms: TEST_UNIX_MILLIS,
        owner: Some("worker-1".to_string()),
        created_at_ms: TEST_UNIX_MILLIS,
        updated_at_ms: TEST_UNIX_MILLIS,
        completed_at_ms: None,
        last_error: None,
    }
}

fn test_temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "raktar-turn-executor-{name}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

async fn store_with_message_row(
    name: &str,
    send: &raktar_core::RunDecision,
) -> (std::path::PathBuf, StoreHandle, tokio::task::JoinHandle<()>) {
    let dir = test_temp_dir(name);
    let store = Store::open(dir.join("raktar.db")).expect("open store");
    let (handle, join) = StoreHandle::spawn(store, false);
    handle
        .commit(CommitRequest {
            command_id: "cmd-seed-message".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: format!("thread:{THREAD_ID}"),
            command_name: "test.seed".to_string(),
            accepted_at: TEST_UNIX_SECONDS,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: Vec::new(),
            read_model_changes: vec![message_read_model_change(send)],
            queued_actions: Vec::new(),
        })
        .await
        .expect("commit message row");
    (dir, handle, join)
}

async fn store_with_optional_row(
    name: &str,
    row: Option<ReadModelChange>,
) -> (std::path::PathBuf, StoreHandle, tokio::task::JoinHandle<()>) {
    let dir = test_temp_dir(name);
    let store = Store::open(dir.join("raktar.db")).expect("open store");
    let (handle, join) = StoreHandle::spawn(store, false);
    if let Some(change) = row {
        handle
            .commit(CommitRequest {
                command_id: "cmd-seed-row".to_string(),
                target_kind: TargetKind::Thread,
                target: THREAD_ID.to_string(),
                target_stream: format!("thread:{THREAD_ID}"),
                command_name: "test.seed".to_string(),
                accepted_at: TEST_UNIX_SECONDS,
                status: CommandStatus::Accepted,
                error: None,
                reply_text: None,
                events: Vec::new(),
                read_model_changes: vec![change],
                queued_actions: Vec::new(),
            })
            .await
            .expect("commit test row");
    }
    (dir, handle, join)
}

fn expected_start_ids() -> StartTurnIds {
    StartTurnIds {
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        user_message_id: MESSAGE_ID.to_string(),
    }
}

async fn finish_test_store(
    dir: std::path::PathBuf,
    store: StoreHandle,
    join: tokio::task::JoinHandle<()>,
) {
    store.shutdown().await;
    // Wait for the store task to release the database before removing the temp folder.
    let _ = join.await;
    // Best-effort cleanup of the temporary test folder.
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b26_b27_missing_thread_is_not_treated_as_success() {
    let (_state, send) = seeded_state_and_send();
    let action = queued_start_action(&send);
    let mut orphan = DecisionState::default();
    for event in &send.events {
        if event.event_type == RUN_CREATED_EVENT || event.event_type == ATTEMPT_CREATED_EVENT {
            orphan = apply(orphan, event).expect("apply run or attempt");
        }
    }
    assert!(orphan.thread(THREAD_ID).is_none());
    let (dir, store, join) = store_with_message_row("missing-thread", &send).await;
    let result = resolve_start_action(&store, &orphan, &action).await;
    assert!(
        result.is_err(),
        "missing thread with existing run and attempt must fail, not succeed"
    );
    finish_test_store(dir, store, join).await;
}

#[tokio::test]
async fn b26_deleted_thread_skips_turn_start_cleanly() {
    let (state, send) = seeded_state_and_send();
    let action = queued_start_action(&send);
    let delete = decide(
        &state,
        &Command::DeleteThread(DeleteThread {
            command_id: "cmd-delete".to_string(),
            event_id: "evt-delete".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            open_items: Vec::new(),
        }),
    )
    .expect("delete thread");
    let after_delete = apply_all(state, &delete.events);
    assert!(
        after_delete
            .thread(THREAD_ID)
            .is_some_and(|thread| thread.deleted_at.is_some())
    );
    let (dir, store, join) = store_with_message_row("deleted-thread", &send).await;
    let result = resolve_start_action(&store, &after_delete, &action).await;
    assert_eq!(result, Ok(None));
    finish_test_store(dir, store, join).await;
}

#[tokio::test]
async fn missing_user_message_row_returns_unreadable_failure() {
    let (state, send) = seeded_state_and_send();
    let action = queued_start_action(&send);
    let (dir, store, join) = store_with_optional_row("missing-message", None).await;
    let result = resolve_start_action(&store, &state, &action).await;
    assert_eq!(
        result,
        Err(Box::new(StartResolveFailure::Unreadable {
            ids: Some(expected_start_ids()),
            error: FailureItem {
                tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
                code: None,
                message: "The user message for this turn could not be read.".to_string(),
            },
        }))
    );
    finish_test_store(dir, store, join).await;
}

#[tokio::test]
async fn corrupt_user_message_row_returns_unreadable_failure() {
    let (state, send) = seeded_state_and_send();
    let action = queued_start_action(&send);
    let corrupt_row = ReadModelChange::Put {
        kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
        key: MESSAGE_ID.to_string(),
        record_text: "not-a-valid-record".to_string(),
        thread_id: Some(THREAD_ID.to_string()),
        place: Some(1),
    };
    let (dir, store, join) = store_with_optional_row("corrupt-message", Some(corrupt_row)).await;
    let result = resolve_start_action(&store, &state, &action).await;
    assert_eq!(
        result,
        Err(Box::new(StartResolveFailure::Unreadable {
            ids: Some(expected_start_ids()),
            error: FailureItem {
                tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
                code: None,
                message: "The stored turn input could not be decoded.".to_string(),
            },
        }))
    );
    finish_test_store(dir, store, join).await;
}

#[cfg(feature = "test-support")]
#[tokio::test]
async fn store_read_failure_returns_store_failure() {
    let (state, send) = seeded_state_and_send();
    let action = queued_start_action(&send);
    let (dir, store, join) = store_with_message_row("store-read-fault", &send).await;
    store.fail_next_reads_for_kind(ACTIVITY_ITEM_RECORD_KIND, 1);
    let result = resolve_start_action(&store, &state, &action).await;
    assert_eq!(
        result,
        Err(Box::new(StartResolveFailure::Store(
            crate::store_task::StoreTaskError::Unavailable
        )))
    );
    assert_eq!(store.read_failure_count(ACTIVITY_ITEM_RECORD_KIND), 1);
    finish_test_store(dir, store, join).await;
}

#[test]
fn steer_decode_error_extracts_ids_and_builds_failure() {
    let body = Value::Record(vec![
        ("run_id".to_string(), Value::Text(RUN_ID.to_string())),
        (
            "attempt_id".to_string(),
            Value::Text(ATTEMPT_ID.to_string()),
        ),
        ("mode".to_string(), Value::Text("invalid-mode".to_string())),
    ]);
    let error = decode_steer_turn_ids(&body).expect_err("steer body must fail to decode");
    assert_eq!(
        extract_run_and_attempt_ids(&body),
        Some((RUN_ID.to_string(), ATTEMPT_ID.to_string()))
    );
    assert_eq!(
        unreadable_failure(&error),
        FailureItem {
            tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
            code: None,
            message: unreadable_reason(&error).to_string(),
        }
    );
}

#[test]
fn steer_extract_ids_rejects_corrupt_missing_and_empty_fields() {
    let cases = [
        Value::Text("not-a-record".to_string()),
        Value::Record(vec![
            ("run_id".to_string(), Value::Text(String::new())),
            (
                "attempt_id".to_string(),
                Value::Text(ATTEMPT_ID.to_string()),
            ),
        ]),
        Value::Record(vec![
            ("run_id".to_string(), Value::Text(RUN_ID.to_string())),
            ("attempt_id".to_string(), Value::Text(String::new())),
        ]),
        Value::Record(vec![
            ("run_id".to_string(), Value::Bool(true)),
            (
                "attempt_id".to_string(),
                Value::Text(ATTEMPT_ID.to_string()),
            ),
        ]),
        Value::Record(vec![(
            "run_id".to_string(),
            Value::Text(RUN_ID.to_string()),
        )]),
    ];
    for body in cases {
        assert_eq!(extract_run_and_attempt_ids(&body), None);
    }
}

#[tokio::test]
async fn corrupt_steer_body_completes_without_retrying() {
    let dir = test_temp_dir("corrupt-steer");
    let identity = load_or_create_environment_identity(&dir).expect("load identity");
    let store = Store::open(dir.join("raktar.db")).expect("open store");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let executor = TurnActionExecutor::new(
        system.store_handle(),
        system.handle(),
        ProviderSlot::default(),
    );
    let corrupt_action = queued_steer_action(Value::Text("not-a-record".to_string()));
    assert_eq!(
        extract_run_and_attempt_ids(&corrupt_action.request_body),
        None
    );
    assert_eq!(executor.execute_steer(&corrupt_action).await, Ok(()));
    system.shutdown().await;
    // Best-effort cleanup of the temporary test folder.
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn unreadable_steer_with_ids_reports_failure_and_completes() {
    let dir = test_temp_dir("unreadable-steer-with-ids");
    let identity = load_or_create_environment_identity(&dir).expect("load identity");
    let store = Store::open(dir.join("raktar.db")).expect("open store");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let executor = TurnActionExecutor::new(
        system.store_handle(),
        system.handle(),
        ProviderSlot::default(),
    );
    let partial_body = Value::Record(vec![
        ("run_id".to_string(), Value::Text(RUN_ID.to_string())),
        (
            "attempt_id".to_string(),
            Value::Text(ATTEMPT_ID.to_string()),
        ),
    ]);
    let action = queued_steer_action(partial_body);
    assert_eq!(executor.execute_steer(&action).await, Ok(()));
    system.shutdown().await;
    // Best-effort cleanup of the temporary test folder.
    let _ = std::fs::remove_dir_all(&dir);
}
