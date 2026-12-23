use std::fs;
use std::time::Duration;

use crate::common::{TempHome, WAIT_TIMEOUT, free_loopback_port, parse_logs, spawn_ready};
use crate::ready_check_support::{
    AdvanceClock, base_config, follow_up, start_rig, wait_for_record,
};
use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID,
};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettingsSaved, ProviderStatus, ToValue,
    VALUE_VERSION, Value, to_text, write,
};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::environment_parts::{local_agent_settings, read_server_settings};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::value_records::{delete_value_record, read_value_record, value_record_path};
use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, StoreOptions,
    TargetKind,
};

use super::support::{
    digest_hex, files_containing, helper_settings, plain_settings, ready_rig_on_home,
    save_settings, seed_old_store, settings_with_secret, stored_events, stored_replies,
    stored_settings_row, wait_check_finished, wait_report_digest,
};
use super::{TARGET_ENV, WARNING_EVENT};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a54_b192_agent_receives_replaced_and_kept_sensitive_values() {
    let clock = AdvanceClock::new();
    let mut rig = start_rig("sensitive-agent", clock.clone(), base_config(clock.clone())).await;
    let report = rig.home.path.join("agent-report.txt");
    let outcome = save_settings(
        &rig,
        "cmd-one",
        settings_with_secret(&report, "first", false),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"first"));
    fs::remove_file(&report).expect("clear report");
    let outcome = save_settings(
        &rig,
        "cmd-two",
        settings_with_secret(&report, "second", false),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"second"));
    fs::remove_file(&report).expect("clear report");
    let mut kept = settings_with_secret(&report, "ignored", true);
    kept.environment[1].redacted = true;
    let outcome = save_settings(&rig, "cmd-three", kept).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"second"));
    fs::remove_file(&report).expect("clear report");
    let outcome = save_settings(&rig, "cmd-remove", helper_settings(&report)).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b""));
    rig.system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b195_failed_commit_keeps_value_records() {
    let home = TempHome::new("sensitive-a55-commit");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let options = StoreOptions {
        busy_timeout: Duration::from_millis(100),
    };
    let store =
        Store::open_with_options(state_home::database_path(&home.path), options).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("command system");
    let handle = system.handle();
    let mut first = plain_settings("agent", &[]);
    first.environment.push(LocalAgentEnvironmentVariable {
        name: TARGET_ENV.to_string(),
        value: "first".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = handle
        .save_local_agent_settings("cmd-first", first.clone())
        .await
        .expect("first save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    let blocker =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    let mut second = first.clone();
    second.environment[0].value = "second".to_string();
    let error = handle
        .save_local_agent_settings("cmd-new", second)
        .await
        .expect_err("commit must fail");
    assert_eq!(error.tag(), "busy");
    let mut removal = first;
    removal.environment[0].value.clear();
    removal.environment[0].redacted = false;
    let error = handle
        .save_local_agent_settings("cmd-remove", removal)
        .await
        .expect_err("commit must fail");
    assert!(!error.tag().is_empty());
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some("first".to_string())
    );
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_e27_unreadable_and_absent_value_records() {
    let home = TempHome::new("sensitive-a55-e27");
    let clock = AdvanceClock::new();
    let mut rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let outcome = save_settings(
        &rig,
        "cmd-first",
        settings_with_secret(&report, "first-secret", false),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"first-secret"));
    let value_path = value_record_path(&rig.home.path, LOCAL_PROVIDER_ID, TARGET_ENV);
    let home = rig.home;
    rig.system.shutdown().await;
    fs::write(&value_path, [0xff, 0xfe, 0x00]).expect("make record unreadable");
    let mut restarted = ready_rig_on_home(home, clock.clone());
    let record = wait_for_record(&restarted, |record| {
        record.status == ProviderStatus::Error
            && record
                .message
                .as_deref()
                .is_some_and(|message| message.contains(TARGET_ENV))
    })
    .await;
    assert!(!record.found);
    let state = restarted
        .system
        .handle()
        .decision_state()
        .await
        .expect("state");
    assert!(!state.settings_file_rejected());
    let server_settings = read_server_settings(&restarted.system.store_handle())
        .await
        .expect("server settings");
    assert!(server_settings.problem.is_none());
    let view = local_agent_settings(&restarted.system.store_handle())
        .await
        .expect("view");
    assert!(view[0].environment_variables[1].redacted);
    let report = restarted.home.path.join("agent-report.txt");
    fs::remove_file(&report).expect("clear report");
    let outcome = save_settings(
        &restarted,
        "cmd-new",
        settings_with_secret(&report, "new-secret", false),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"new-secret"));
    assert_eq!(
        read_value_record(&restarted.home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some("new-secret".to_string())
    );
    let home = restarted.home;
    restarted.system.shutdown().await;
    delete_value_record(&home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("delete record");
    let report = home.path.join("agent-report.txt");
    fs::remove_file(&report).expect("clear report");
    let mut absent = ready_rig_on_home(home, clock);
    wait_report_digest(&report, &digest_hex(b""));
    let state = absent
        .system
        .handle()
        .decision_state()
        .await
        .expect("state");
    assert!(!state.settings_file_rejected());
    let view = local_agent_settings(&absent.system.store_handle())
        .await
        .expect("view");
    assert!(view[0].environment_variables[1].redacted);
    assert_eq!(view[0].environment_variables[1].value, None);
    absent.system.shutdown().await;
}

/// Spec 15 B198: while the server rejects the settings file, it keeps value records.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b192_b198_rejected_settings_file_keeps_value_records() {
    let home = TempHome::new("sensitive-a55-rejected");
    let clock = AdvanceClock::new();
    let mut rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let outcome = save_settings(
        &rig,
        "cmd-first",
        settings_with_secret(&report, "kept-secret", false),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"kept-secret"));
    let home = rig.home;
    rig.system.shutdown().await;
    fs::remove_file(&report).expect("clear report");
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    let payload = Value::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        Value::Text("a".repeat(65)),
    )]);
    let record_text = write(&payload, VALUE_VERSION).expect("encode name");
    connection
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, record_text],
        )
        .expect("seed bad name");
    drop(connection);
    let mut restarted = ready_rig_on_home(home, clock);
    wait_check_finished(&restarted.handle);
    let state = restarted
        .system
        .handle()
        .decision_state()
        .await
        .expect("state");
    assert!(state.settings_file_rejected());
    assert_eq!(
        read_value_record(&restarted.home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some("kept-secret".to_string())
    );
    assert!(!report.exists(), "no agent may run with defaults");
    restarted.system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a56_b199_b201_migration_moves_current_value_and_cleans_old_copies() {
    let home = TempHome::new("sensitive-a56-migrate");
    let report = home.path.join("agent-report.txt");
    let old_value = "migration-old-secret";
    let current_value = "migration-current-secret";
    seed_old_store(&home, old_value, current_value, &report, false);
    let clock = AdvanceClock::new();
    let mut rig = ready_rig_on_home(home, clock.clone());
    wait_report_digest(&report, &digest_hex(current_value.as_bytes()));
    wait_check_finished(&rig.handle);
    let state = rig.system.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some(current_value.to_string())
    );
    let store = Store::open(state_home::database_path(&rig.home.path)).expect("store");
    let events = stored_events(&store);
    let replies = stored_replies(&store);
    let row = stored_settings_row(&store);
    assert!(!store
        .read_events(&EventFilter::default())
        .expect("all")
        .iter()
        .any(|event| event.payload.contains(old_value)
            || event.payload.contains(current_value)));
    assert!(!replies.iter().any(|(_, reply)| {
        reply
            .as_deref()
            .is_some_and(|text| text.contains(old_value) || text.contains(current_value))
    }));
    assert!(
        !row.as_deref()
            .is_some_and(|text| text.contains(old_value) || text.contains(current_value))
    );
    let home = rig.home;
    rig.system.shutdown().await;
    {
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store = Store::open(state_home::database_path(&home.path)).expect("reopen");
        let mut system =
            CommandSystem::start_with_follow_up(store, identity, follow_up(clock.clone()))
                .expect("second start");
        system.shutdown().await;
    }
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen");
    assert_eq!(stored_events(&store), events);
    assert_eq!(stored_replies(&store), replies);
    assert_eq!(stored_settings_row(&store), row);
    let old_hits = files_containing(&home.path, old_value);
    assert!(old_hits.is_empty(), "old value remains: {old_hits:?}");
    let current_hits = files_containing(&home.path, current_value);
    let expected_path = value_record_path(&home.path, LOCAL_PROVIDER_ID, TARGET_ENV);
    assert!(
        current_hits.contains(&expected_path),
        "current value must be in its value record"
    );
}

#[test]
fn a56_b201_unreadable_older_event_warns_once_and_hides_old_value() {
    let home = TempHome::new("sensitive-a56-unreadable");
    let report = home.path.join("agent-report.txt");
    let old_value = "UNREADABLE-OLD-SECRET-VALUE";
    let current_value = "CURRENT-VALUE-AFTER-MIGRATION";
    seed_old_store(&home, old_value, current_value, &report, true);
    let port = free_loopback_port("127.0.0.1");
    let process = spawn_ready(&home.path, "127.0.0.1", port);
    let warning = process.wait_for_stderr_line(WARNING_EVENT, WAIT_TIMEOUT);
    wait_report_digest(&report, &digest_hex(current_value.as_bytes()));
    let output = process.finish();
    let mut lines = vec![warning];
    lines.extend(output.stderr);
    let logs = parse_logs(&lines);
    let warnings = logs
        .iter()
        .filter(|log| log["event"] == WARNING_EVENT)
        .count();
    assert_eq!(warnings, 1);
    assert!(!logs.iter().any(|log| log.to_string().contains(old_value)));
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    assert!(
        !store
            .read_events(&EventFilter::default())
            .expect("events")
            .iter()
            .any(|event| event.payload.contains(old_value))
    );
    let hits = files_containing(&home.path, old_value);
    assert!(hits.is_empty(), "old value remains: {hits:?}");
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some(current_value.to_string())
    );
}

#[test]
fn value_record_read_delete_and_missing_file_are_values() {
    let home = TempHome::new("sensitive-value-record");
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "MISSING").expect("missing"),
        None
    );
    delete_value_record(&home.path, LOCAL_PROVIDER_ID, "MISSING").expect("delete missing");
    delete_value_record(&home.path, LOCAL_PROVIDER_ID, "MISSING").expect("repeat delete");
    assert!(read_value_record(&home.path, "../bad", "NAME").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f1_b195_apply_failure_after_commit_retries_and_matches_state() {
    let home = TempHome::new("sensitive-f1-apply");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("command system");
    let handle = system.handle();
    let mut first = plain_settings("agent", &[]);
    first.environment.push(LocalAgentEnvironmentVariable {
        name: "FAIL_DELETE_VAR".to_string(),
        value: "old-value".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = handle
        .save_local_agent_settings("cmd-f1-save", first)
        .await
        .expect("save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "FAIL_DELETE_VAR").expect("read"),
        Some("old-value".to_string())
    );
    raktar_server::value_records::fail_value_record_delete("FAIL_DELETE_VAR", 1);
    let outcome = handle
        .save_local_agent_settings("cmd-f1-remove", plain_settings("agent", &[]))
        .await
        .expect("remove");
    let saved = match outcome {
        SettingsSaveOutcome::Saved(saved) => saved,
        other => panic!("remove must pass after retry: {other:?}"),
    };
    assert!(saved.environment.is_empty());
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "FAIL_DELETE_VAR").expect("read"),
        None
    );
    assert!(!value_record_path(&home.path, LOCAL_PROVIDER_ID, "FAIL_DELETE_VAR").exists());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f1_b195_apply_failure_after_commit_returns_saved_and_clean_stop_cleans() {
    let home = TempHome::new("sensitive-f1-apply-persist");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("command system");
    let handle = system.handle();
    let mut first = plain_settings("agent", &[]);
    first.environment.push(LocalAgentEnvironmentVariable {
        name: "FAIL_PERSIST_VAR".to_string(),
        value: "old-clean-value".to_string(),
        sensitive: true,
        redacted: false,
    });
    handle
        .save_local_agent_settings("cmd-f1p-save", first)
        .await
        .expect("save");
    raktar_server::value_records::fail_value_record_delete("FAIL_PERSIST_VAR", 100);
    let outcome = handle
        .save_local_agent_settings("cmd-f1p-remove", plain_settings("agent", &[]))
        .await
        .expect("remove");
    let saved = match outcome {
        SettingsSaveOutcome::Saved(saved) => saved,
        other => panic!("committed removal must report saved: {other:?}"),
    };
    assert!(saved.environment.is_empty());
    assert!(
        value_record_path(&home.path, LOCAL_PROVIDER_ID, "FAIL_PERSIST_VAR").exists(),
        "the delete step must still be pending"
    );
    assert_eq!(
        fs::read_to_string(value_record_path(
            &home.path,
            LOCAL_PROVIDER_ID,
            "FAIL_PERSIST_VAR"
        ))
        .expect("truncated record"),
        ""
    );
    assert!(files_containing(&home.path, "old-clean-value").is_empty());
    raktar_server::value_records::fail_value_record_delete("FAIL_PERSIST_VAR", 0);
    drop(handle);
    system.shutdown().await;
    assert!(!value_record_path(&home.path, LOCAL_PROVIDER_ID, "FAIL_PERSIST_VAR").exists());
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "FAIL_PERSIST_VAR").expect("read"),
        None
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f1_b195_stop_between_commit_and_apply_reconcile_at_start() {
    let home = TempHome::new("sensitive-f1-stop");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("command system");
    let handle = system.handle();
    let mut first = plain_settings("agent", &[]);
    first.environment.push(LocalAgentEnvironmentVariable {
        name: "ORPHAN_STOP_VAR".to_string(),
        value: "orphan-secret".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = handle
        .save_local_agent_settings("cmd-f1-seed", first)
        .await
        .expect("seed save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    drop(handle);
    system.shutdown().await;
    let value_path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "ORPHAN_STOP_VAR");
    assert!(value_path.exists());
    let empty = plain_settings("agent", &[]);
    let payload = LocalAgentSettingsSaved {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        settings: empty.clone(),
    }
    .to_value();
    let event = Event {
        event_sequence: 0,
        event_id: "evt-f1-stop".to_string(),
        command_id: Some("cmd-f1-stop".to_string()),
        stream: "environment:seed".to_string(),
        stream_position: 2,
        event_type: LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    };
    let reply = write(
        &Value::Variant {
            tag: "local_agent_settings_saved".to_string(),
            value: Box::new(empty.to_value()),
        },
        VALUE_VERSION,
    )
    .expect("reply");
    let request = CommitRequest {
        command_id: "cmd-f1-stop".to_string(),
        target_kind: TargetKind::Project,
        target: "environment".to_string(),
        target_stream: "environment:seed".to_string(),
        command_name: raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: Some(reply),
        events: vec![NewEvent {
            event_id: event.event_id.clone(),
            stream: event.stream.clone(),
            stream_position: i64::try_from(event.stream_position).expect("position"),
            event_type: event.event_type.clone(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: to_text(&event).expect("event"),
            schema_version: i64::try_from(VALUE_VERSION).expect("version"),
        }],
        read_model_changes: vec![ReadModelChange::Put {
            kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
            key: LOCAL_PROVIDER_ID.to_string(),
            record_text: to_text(&empty).expect("settings"),
        }],
        queued_actions: Vec::new(),
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    store.commit(request).expect("commit removal");
    assert!(value_path.exists());
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut restarted = CommandSystem::start(store, identity).expect("restart");
    assert!(!value_path.exists());
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "ORPHAN_STOP_VAR").expect("read"),
        None
    );
    let state = restarted.handle().decision_state().await.expect("state");
    assert!(!state.settings_file_rejected());
    restarted.shutdown().await;
}
