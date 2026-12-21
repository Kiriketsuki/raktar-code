mod common;

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use common::{QUIET_WAIT, TempHome, WAIT_TIMEOUT};
use raktar_core::{DISPLAY_NAME_SET_EVENT, Reply};
use raktar_messages::{Event, VALUE_VERSION, Value, from_text};
use raktar_server::command_task::{
    CommandError, CommandOutcome, CommandPayload, CommandRequest, CommandSystem,
};
use raktar_server::profile::build_environment_profile;
use raktar_server::state_home;
use raktar_server::store_task::StoreTaskError;
use raktar_store::{
    CommandStatus as StoreCommandStatus, ErrorKind as StoreErrorKind, EventFilter, Store,
    StoreOptions, TargetKind,
};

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
        reply: Reply::DisplayNameSet {
            display_name: name.to_string(),
        },
        cursor,
    }
}

fn conflict_request(command_id: &str, target_kind: TargetKind, target: &str) -> CommandRequest {
    CommandRequest {
        command_id: command_id.to_string(),
        target_kind,
        target: target.to_string(),
        payload: CommandPayload::SetDisplayName {
            display_name: "Other Name".to_string(),
        },
    }
}

#[tokio::test]
async fn a5_two_subscribers_receive_committed_events_in_sequence_order() {
    let home = TempHome::new("a5");
    let (_identity, mut system) = start_home(&home);
    let handle = system.handle();
    let mut first_sub = handle.subscribe();
    let mut second_sub = handle.subscribe();
    let first = wait_for(handle.set_display_name("cmd-1", DISPLAY_NAME))
        .await
        .expect("first command");
    assert!(!first.repeat);
    assert_eq!(first.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let second = wait_for(handle.set_display_name("cmd-2", SECOND_DISPLAY_NAME))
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
    let (identity, mut system) = start_home(&home);
    let handle = system.handle();
    let first = wait_for(handle.set_display_name("cmd-1", DISPLAY_NAME))
        .await
        .expect("first command");
    assert_eq!(first.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let state_after_first = wait_for(handle.decision_state()).await.expect("state");
    assert_eq!(state_after_first.display_name(), Some(DISPLAY_NAME));
    assert_eq!(state_after_first.environment_stream_position(), 1);
    let mut subscriber = handle.subscribe();
    let repeated = wait_for(handle.set_display_name("cmd-1", DISPLAY_NAME))
        .await
        .expect("repeat command");
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, first.outcome);
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        state_after_first
    );
    let extra = tokio::time::timeout(QUIET_WAIT, subscriber.recv()).await;
    assert!(extra.is_err(), "repeat published event: {extra:?}");
    let thread_conflict =
        wait_for(handle.submit(conflict_request("cmd-1", TargetKind::Thread, "thread-1")))
            .await
            .expect_err("thread conflict");
    assert_eq!(thread_conflict, CommandError::Conflict);
    let project_conflict = wait_for(handle.submit(conflict_request(
        "cmd-1",
        TargetKind::Project,
        "other-target",
    )))
    .await
    .expect_err("project conflict");
    assert_eq!(project_conflict, CommandError::Conflict);
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        state_after_first
    );
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, DISPLAY_NAME);
    {
        let store = Store::open(state_home::database_path(&home.path)).expect("read store");
        let events = store.read_events(&EventFilter::default()).expect("events");
        assert_eq!(events.len(), 1);
        let expected_version = i64::try_from(VALUE_VERSION).expect("schema version");
        assert_eq!(events[0].schema_version, expected_version);
        let decoded: Event = from_text(&events[0].payload).expect("decode event");
        assert_eq!(decoded.event_type, DISPLAY_NAME_SET_EVENT);
        assert_eq!(decoded.payload, display_name_payload(DISPLAY_NAME));
        let record = store
            .command_record("cmd-1")
            .expect("record")
            .expect("stored record");
        assert_eq!(record.status, StoreCommandStatus::Accepted);
        assert!(record.reply_text.is_some());
    }
    drop(handle);
    system.shutdown().await;

    let mut system = start_system(&home.path, &identity, StoreOptions::default());
    let handle = system.handle();
    let replayed = wait_for(handle.decision_state()).await.expect("state");
    assert_eq!(replayed, state_after_first);
    let after_restart = wait_for(handle.set_display_name("cmd-1", DISPLAY_NAME))
        .await
        .expect("repeat after restart");
    assert!(after_restart.repeat);
    assert_eq!(after_restart.outcome, first.outcome);
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        state_after_first
    );
    {
        let store = Store::open(state_home::database_path(&home.path)).expect("store");
        let events = store.read_events(&EventFilter::default()).expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(store.latest_sequence().expect("latest"), 1);
    }
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a8_stored_rejection_repeats_and_conflicts_across_restart() {
    let home = TempHome::new("a8");
    let (identity, mut system) = start_home(&home);
    let handle = system.handle();
    let initial = wait_for(handle.decision_state()).await.expect("state");
    let rejection = wait_for(handle.set_display_name("cmd-reject", "   "))
        .await
        .expect("rejected reply");
    assert!(!rejection.repeat);
    let first_rejection = match &rejection.outcome {
        CommandOutcome::Rejected { rejection, cursor } => {
            assert_eq!(*cursor, 0);
            assert_eq!(rejection.tag, "display-name-empty");
            assert!(!rejection.message.is_empty());
            rejection.clone()
        }
        other => panic!("expected rejection, got {other:?}"),
    };
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        initial
    );
    let repeated = wait_for(handle.set_display_name("cmd-reject", "   "))
        .await
        .expect("repeat rejection");
    assert!(repeated.repeat);
    assert_eq!(repeated.outcome, rejection.outcome);
    let stored_wins = wait_for(handle.set_display_name("cmd-reject", DISPLAY_NAME))
        .await
        .expect("stored rejection wins");
    assert!(stored_wins.repeat);
    assert_eq!(stored_wins.outcome, rejection.outcome);
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        initial
    );
    let conflict = wait_for(handle.submit(conflict_request(
        "cmd-reject",
        TargetKind::Thread,
        "thread-1",
    )))
    .await
    .expect_err("conflict");
    assert_eq!(conflict, CommandError::Conflict);
    {
        let store = Store::open(state_home::database_path(&home.path)).expect("store");
        assert!(
            store
                .read_events(&EventFilter::default())
                .expect("events")
                .is_empty()
        );
        let record = store
            .command_record("cmd-reject")
            .expect("record")
            .expect("stored record");
        assert_eq!(record.status, StoreCommandStatus::Rejected);
        assert_eq!(record.error.as_deref(), Some(first_rejection.tag.as_str()));
        assert_eq!(record.result_sequence, 0);
    }
    drop(handle);
    system.shutdown().await;

    let mut system = start_system(&home.path, &identity, StoreOptions::default());
    let handle = system.handle();
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        initial
    );
    let after_restart = wait_for(handle.set_display_name("cmd-reject", "   "))
        .await
        .expect("rejection after restart");
    assert!(after_restart.repeat);
    assert_eq!(after_restart.outcome, rejection.outcome);
    let stored_wins = wait_for(handle.set_display_name("cmd-reject", DISPLAY_NAME))
        .await
        .expect("stored rejection wins after restart");
    assert!(stored_wins.repeat);
    assert_eq!(stored_wins.outcome, rejection.outcome);
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        initial
    );
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn failed_commit_changes_no_decision_state() {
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
    let initial = wait_for(handle.decision_state()).await.expect("state");
    let blocker = rusqlite::Connection::open(&db_path).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    let error = wait_for(handle.set_display_name("cmd-fail", DISPLAY_NAME))
        .await
        .expect_err("commit fails");
    match error {
        CommandError::Store(StoreTaskError::Store(store_error)) => {
            assert_eq!(store_error.kind(), StoreErrorKind::Busy);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(
        wait_for(handle.decision_state()).await.expect("state"),
        initial
    );
    let extra = tokio::time::timeout(QUIET_WAIT, subscriber.recv()).await;
    assert!(extra.is_err(), "failed commit published: {extra:?}");
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_ne!(profile.display_name, DISPLAY_NAME);
    let retry = wait_for(handle.set_display_name("cmd-fail", DISPLAY_NAME))
        .await
        .expect("retry succeeds");
    assert!(!retry.repeat);
    assert_eq!(retry.outcome, accepted_outcome(DISPLAY_NAME, 1));
    let state = wait_for(handle.decision_state()).await.expect("state");
    assert_eq!(state.display_name(), Some(DISPLAY_NAME));
    assert_eq!(state.environment_stream_position(), 1);
    let event = wait_for(subscriber.recv()).await.expect("published event");
    assert_eq!(event.sequence, 1);
    let profile = build_environment_profile(&home.path).expect("profile");
    assert_eq!(profile.display_name, DISPLAY_NAME);
    {
        let store = Store::open(&db_path).expect("store");
        let events = store.read_events(&EventFilter::default()).expect("events");
        assert_eq!(events.len(), 1);
        let record = store
            .command_record("cmd-fail")
            .expect("record")
            .expect("stored record");
        assert_eq!(record.status, StoreCommandStatus::Accepted);
    }
    drop(handle);
    system.shutdown().await;
}
