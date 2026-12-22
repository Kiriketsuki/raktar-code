mod common;

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use common::{QUIET_WAIT, TempHome, WAIT_TIMEOUT};
use raktar_core::{
    DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT, DecisionState, KEYBOARD_BINDING_KIND,
    KEYBOARD_BINDING_RESET_EVENT, KEYBOARD_BINDING_SAVED_EVENT, KeyboardBindingRule, Reply,
};
use raktar_messages::{Event, VALUE_VERSION, Value, from_text};
use raktar_server::command_task::{
    CommandError, CommandHandle, CommandOutcome, CommandPayload, CommandReply, CommandRequest,
    CommandSystem,
};
use raktar_server::profile::build_environment_profile;
use raktar_server::state_home;
use raktar_server::store_task::StoreTaskError;
use raktar_store::{
    CommandStatus as StoreCommandStatus, ErrorKind as StoreErrorKind, EventFilter, Store,
    StoreOptions, TargetKind,
};
use raktar_wire::SERVER_SETTINGS_SAVE;

const DISPLAY_NAME: &str = "Work Desk";
const SECOND_DISPLAY_NAME: &str = "Studio Desk";

async fn wait_for<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(WAIT_TIMEOUT, future)
        .await
        .expect("operation timed out")
}

fn start_system(home: &Path, identity: &str, options: StoreOptions) -> CommandSystem {
    let path = state_home::database_path(home);
    let store = Store::open_with_options(path, options).expect("open store");
    CommandSystem::start(store, identity.to_string()).expect("start command system")
}

fn start_home(home: &TempHome) -> (String, CommandSystem) {
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let system = start_system(&home.path, &identity, StoreOptions::default());
    (identity, system)
}

fn display_name_payload(name: &str) -> Value {
    Value::Record(vec![(
        "display_name".to_string(),
        Value::Text(name.to_string()),
    )])
}

fn accepted_outcome(name: &str, cursor: i64) -> CommandOutcome {
    CommandOutcome::Accepted {
        reply: Reply::ServerSettingsSaved {
            display_name: name.to_string(),
        },
        cursor,
    }
}

fn conflict_request(command_id: &str, target_kind: TargetKind, target: &str) -> CommandRequest {
    CommandRequest {
        command_id: command_id.to_string(),
        command_name: SERVER_SETTINGS_SAVE.to_string(),
        target_kind,
        target: target.to_string(),
        payload: CommandPayload::SaveServerSettings {
            display_name: Some("Other Name".to_string()),
        },
    }
}

async fn set_name(handle: &CommandHandle, command_id: &str, name: &str) -> CommandReply {
    wait_for(handle.save_server_settings(command_id, Some(name)))
        .await
        .expect("command reply")
}

async fn current_state(handle: &CommandHandle) -> DecisionState {
    wait_for(handle.decision_state())
        .await
        .expect("decision state")
}

async fn conflict_for(
    handle: &CommandHandle,
    command_id: &str,
    target_kind: TargetKind,
    target: &str,
) -> CommandError {
    wait_for(handle.submit(conflict_request(command_id, target_kind, target)))
        .await
        .expect_err("command conflict")
}

fn store_at(home: &TempHome) -> Store {
    Store::open(state_home::database_path(&home.path)).expect("open store")
}

fn rejection_tag_and_cursor(reply: &CommandReply) -> (String, i64) {
    match &reply.outcome {
        CommandOutcome::Rejected { rejection, cursor } => {
            assert!(!rejection.message.is_empty());
            (rejection.tag.clone(), *cursor)
        }
        other => panic!("expected rejection, got {other:?}"),
    }
}

fn assert_stored_accepted(home: &TempHome, command_id: &str) {
    let store = store_at(home);
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(events.len(), 1);
    let expected_version = i64::try_from(VALUE_VERSION).expect("schema version");
    assert_eq!(events[0].schema_version, expected_version);
    let decoded: Event = from_text(&events[0].payload).expect("decode event");
    assert_eq!(decoded.event_type, DISPLAY_NAME_SET_EVENT);
    assert_eq!(decoded.payload, display_name_payload(DISPLAY_NAME));
    let record = store
        .command_record(command_id)
        .expect("record")
        .expect("stored record");
    assert_eq!(record.status, StoreCommandStatus::Accepted);
    assert!(record.reply_text.is_some());
}

fn assert_stored_rejected(home: &TempHome, command_id: &str, tag: &str) {
    let store = store_at(home);
    assert!(
        store
            .read_events(&EventFilter::default())
            .expect("events")
            .is_empty()
    );
    let record = store
        .command_record(command_id)
        .expect("record")
        .expect("stored record");
    assert_eq!(record.status, StoreCommandStatus::Rejected);
    assert_eq!(record.error.as_deref(), Some(tag));
    assert_eq!(record.outcome_sequence, 0);
}

#[tokio::test]
async fn a5_two_subscribers_receive_committed_events_in_sequence_order() {
    let home = TempHome::new("a5");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let mut first_sub = handle.subscribe();
    let mut second_sub = handle.subscribe();
    let first = wait_for(handle.save_server_settings("cmd-1", Some(DISPLAY_NAME)))
        .await
        .expect("first command");
    assert!(!first.repeat);
    assert_eq!(first.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let second = wait_for(handle.save_server_settings("cmd-2", Some(SECOND_DISPLAY_NAME)))
        .await
        .expect("second command");
    assert_eq!(second.outcome, accepted_outcome(SECOND_DISPLAY_NAME, 2));
    for subscriber in [&mut first_sub, &mut second_sub] {
        let one = wait_for(subscriber.recv()).await.expect("first event");
        let two = wait_for(subscriber.recv()).await.expect("second event");
        assert_eq!(one.sequence, 1);
        assert_eq!(one.event.event_sequence, 1);
        assert_eq!(one.event.stream_position, 1);
        assert_eq!(one.event.event_type, DISPLAY_NAME_SET_EVENT);
        assert_eq!(one.event.payload, display_name_payload(DISPLAY_NAME));
        assert_eq!(two.sequence, 2);
        assert_eq!(two.event.event_sequence, 2);
        assert_eq!(two.event.stream_position, 2);
        assert_eq!(two.event.payload, display_name_payload(SECOND_DISPLAY_NAME));
    }
    let extra = tokio::time::timeout(QUIET_WAIT, first_sub.recv()).await;
    assert!(extra.is_err(), "unexpected extra event: {extra:?}");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a7_repeated_command_id_returns_stored_reply_and_conflicts() {
    let home = TempHome::new("a7");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let first = set_name(&handle, "cmd-1", DISPLAY_NAME).await;
    assert_eq!(first.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let state_after_first = current_state(&handle).await;
    assert_eq!(state_after_first.display_name(), Some(DISPLAY_NAME));
    assert_eq!(state_after_first.environment_stream_position(), 1);
    let mut subscriber = handle.subscribe();
    let repeated = set_name(&handle, "cmd-1", DISPLAY_NAME).await;
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, first.outcome);
    assert_eq!(current_state(&handle).await, state_after_first);
    let extra = tokio::time::timeout(QUIET_WAIT, subscriber.recv()).await;
    assert!(extra.is_err(), "repeat published event: {extra:?}");
    assert_eq!(
        conflict_for(&handle, "cmd-1", TargetKind::Thread, "thread-1").await,
        CommandError::Conflict
    );
    assert_eq!(
        conflict_for(&handle, "cmd-1", TargetKind::Project, "other-target").await,
        CommandError::Conflict
    );
    assert_eq!(current_state(&handle).await, state_after_first);
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, DISPLAY_NAME);
    assert_stored_accepted(&home, "cmd-1");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a7_repeated_command_id_survives_restart() {
    let home = TempHome::new("a7-restart");
    let (identity, mut system) = start_home(&home);
    let handle = system.handle();
    let first = set_name(&handle, "cmd-1", DISPLAY_NAME).await;
    let state_before = current_state(&handle).await;
    drop(handle);
    system.shutdown().await;
    let mut system = start_system(&home.path, &identity, StoreOptions::default());
    let handle = system.handle();
    assert_eq!(current_state(&handle).await, state_before);
    let after = set_name(&handle, "cmd-1", DISPLAY_NAME).await;
    assert!(after.repeat);
    assert_eq!(after.outcome, first.outcome);
    assert_eq!(current_state(&handle).await, state_before);
    let store = store_at(&home);
    assert_eq!(
        store
            .read_events(&EventFilter::default())
            .expect("events")
            .len(),
        1
    );
    assert_eq!(store.latest_sequence().expect("latest"), 1);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a8_stored_rejection_repeats_and_conflicts() {
    let home = TempHome::new("a8");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let initial = current_state(&handle).await;
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let rejection = set_name(&handle, "cmd-reject", &over_limit).await;
    assert!(!rejection.repeat);
    let (tag, cursor) = rejection_tag_and_cursor(&rejection);
    assert_eq!((tag.as_str(), cursor), ("display-name-too-long", 0));
    assert_eq!(current_state(&handle).await, initial);
    let repeated = set_name(&handle, "cmd-reject", &over_limit).await;
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, rejection.outcome);
    let stored_wins = set_name(&handle, "cmd-reject", DISPLAY_NAME).await;
    assert!(stored_wins.repeat);
    assert_eq!(stored_wins.outcome, rejection.outcome);
    assert_eq!(current_state(&handle).await, initial);
    assert_eq!(
        conflict_for(&handle, "cmd-reject", TargetKind::Thread, "thread-1").await,
        CommandError::Conflict
    );
    assert_stored_rejected(&home, "cmd-reject", &tag);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a8_stored_rejection_survives_restart() {
    let home = TempHome::new("a8-restart");
    let (identity, mut system) = start_home(&home);
    let handle = system.handle();
    let initial = current_state(&handle).await;
    let over_limit = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let rejection = set_name(&handle, "cmd-reject", &over_limit).await;
    drop(handle);
    system.shutdown().await;
    let mut system = start_system(&home.path, &identity, StoreOptions::default());
    let handle = system.handle();
    assert_eq!(current_state(&handle).await, initial);
    let after = set_name(&handle, "cmd-reject", &over_limit).await;
    assert!(after.repeat);
    assert_eq!(after.outcome, rejection.outcome);
    let stored_wins = set_name(&handle, "cmd-reject", DISPLAY_NAME).await;
    assert!(stored_wins.repeat);
    assert_eq!(stored_wins.outcome, rejection.outcome);
    assert_eq!(current_state(&handle).await, initial);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a21_display_name_command_trims_and_shows_host_name_for_empty() {
    let home = TempHome::new("a21-command");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let default_profile = build_environment_profile(&home.path).expect("default profile");
    assert!(!default_profile.display_name.is_empty());
    let padded = format!("  {DISPLAY_NAME}  ");
    let accepted = set_name(&handle, "cmd-padded", &padded).await;
    assert_eq!(accepted.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let state = current_state(&handle).await;
    assert_eq!(state.display_name(), Some(DISPLAY_NAME));
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, DISPLAY_NAME);
    let empty = set_name(&handle, "cmd-empty", "   ").await;
    assert_eq!(empty.outcome, accepted_outcome("", 2));
    let state = current_state(&handle).await;
    assert_eq!(state.display_name(), Some(""));
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, default_profile.display_name);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a2_failed_commit_changes_no_decision_state() {
    let home = TempHome::new("failed-commit");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let db_path = state_home::database_path(&home.path);
    let options = StoreOptions {
        busy_timeout: Duration::from_millis(100),
    };
    let store = Store::open_with_options(&db_path, options).expect("open store");
    let mut system = CommandSystem::start(store, identity).expect("start system");
    let handle = system.handle();
    let mut subscriber = handle.subscribe();
    let initial = current_state(&handle).await;
    let blocker = rusqlite::Connection::open(&db_path).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    let error = wait_for(handle.save_server_settings("cmd-fail", Some(DISPLAY_NAME)))
        .await
        .expect_err("commit fails");
    match error {
        CommandError::Store(StoreTaskError::Store(store_error)) => {
            assert_eq!(store_error.kind(), StoreErrorKind::Busy);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(current_state(&handle).await, initial);
    let extra = tokio::time::timeout(QUIET_WAIT, subscriber.recv()).await;
    assert!(extra.is_err(), "failed commit published: {extra:?}");
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_ne!(profile.display_name, DISPLAY_NAME);
    let retry = set_name(&handle, "cmd-fail", DISPLAY_NAME).await;
    assert!(!retry.repeat);
    assert_eq!(retry.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let state = current_state(&handle).await;
    assert_eq!(state.display_name(), Some(DISPLAY_NAME));
    assert_eq!(state.environment_stream_position(), 1);
    let event = wait_for(subscriber.recv()).await.expect("published event");
    assert_eq!(event.sequence, 1);
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, DISPLAY_NAME);
    assert_stored_accepted(&home, "cmd-fail");
    drop(handle);
    system.shutdown().await;
}

fn rule(chord: &str) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: "new_thread".to_string(),
        chord: chord.to_string(),
        condition: Some("terminal_not_focused".to_string()),
    }
}

#[tokio::test]
async fn keyboard_binding_save_and_reset_publish_events_and_update_read_models() {
    let home = TempHome::new("keyboard-command");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let mut subscriber = handle.subscribe();
    let default_rule = rule("primary+n");
    let saved = rule("primary+m");
    let reply =
        wait_for(handle.save_keyboard_binding("cmd-k1", saved.clone(), Some(default_rule.clone())))
            .await
            .expect("save binding reply");
    assert_eq!(
        reply.outcome,
        CommandOutcome::Accepted {
            reply: Reply::KeyboardBindingSaved {
                binding: saved.clone()
            },
            cursor: 1,
        }
    );
    let event = wait_for(subscriber.recv()).await.expect("saved event");
    assert_eq!(event.sequence, 1);
    assert_eq!(event.event.event_type, KEYBOARD_BINDING_SAVED_EVENT);
    let state = current_state(&handle).await;
    assert_eq!(state.saved_keyboard_bindings().len(), 1);
    assert_eq!(state.saved_keyboard_bindings()[0].binding, saved);
    let store = store_at(&home);
    assert_eq!(
        store
            .read_model_rows(KEYBOARD_BINDING_KIND)
            .expect("binding rows")
            .len(),
        1
    );

    let reset =
        wait_for(handle.reset_keyboard_binding("cmd-k2", default_rule.clone(), saved.clone()))
            .await
            .expect("reset binding reply");
    assert_eq!(
        reset.outcome,
        CommandOutcome::Accepted {
            reply: Reply::KeyboardBindingReset {
                binding: default_rule,
            },
            cursor: 2,
        }
    );
    let event = wait_for(subscriber.recv()).await.expect("reset event");
    assert_eq!(event.sequence, 2);
    assert_eq!(event.event.event_type, KEYBOARD_BINDING_RESET_EVENT);
    let state = current_state(&handle).await;
    assert!(state.saved_keyboard_bindings().is_empty());
    assert!(
        store
            .read_model_rows(KEYBOARD_BINDING_KIND)
            .expect("binding rows")
            .is_empty()
    );
    drop(handle);
    system.shutdown().await;
}
