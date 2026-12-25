use std::fs;

use crate::common::{TempHome, unique_name};
use crate::ready_check_support::{AdvanceClock, ReadyRig};
use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, encode_local_agent_settings_record,
};
use raktar_messages::{
    Event, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved, ToValue,
    VALUE_VERSION, Value, to_text, write,
};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::value_records::{
    ValueRecordError, delete_all_value_records, fail_value_record_delete, read_value_record,
    value_record_path, write_value_record,
};
use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, TargetKind,
};

use super::TARGET_NAME_ENV;
use super::support::{
    clear_logs, digest_hex, files_containing, helper_settings, install_log_capture,
    lock_log_capture, log_event_count, ready_rig_on_home, save_settings,
    settings_with_named_secret, stored_settings_row, wait_report_digest,
};

async fn stop_ready(rig: ReadyRig) -> TempHome {
    let ReadyRig {
        home, mut system, ..
    } = rig;
    system.shutdown().await;
    home
}

fn settings_without_secret(report: &std::path::Path, target_name: &str) -> LocalAgentSettings {
    let mut settings = helper_settings(report);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: TARGET_NAME_ENV.to_string(),
        value: target_name.to_string(),
        sensitive: false,
        redacted: false,
    });
    settings
}

fn commit_removal(home: &TempHome, settings: &LocalAgentSettings, command_id: &str) {
    let payload = LocalAgentSettingsSaved {
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        settings: settings.clone(),
    }
    .to_value();
    let event = Event {
        event_sequence: 0,
        event_id: format!("evt-{command_id}"),
        command_id: Some(command_id.to_string()),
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
            value: Box::new(settings.to_value()),
        },
        VALUE_VERSION,
    )
    .expect("reply");
    let request = CommitRequest {
        command_id: command_id.to_string(),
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
            record_text: encode_local_agent_settings_record(settings).expect("settings"),
            thread_id: None,
            place: None,
        }],
        queued_actions: Vec::new(),
    };
    let mut store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    store.commit(request).expect("commit removal");
}

fn event_payloads(home: &TempHome) -> Vec<String> {
    Store::open(state_home::database_path(&home.path))
        .expect("store")
        .read_events(&EventFilter::default())
        .expect("events")
        .into_iter()
        .map(|event| event.payload)
        .collect()
}

fn reply_texts(home: &TempHome) -> Vec<String> {
    Store::open(state_home::database_path(&home.path))
        .expect("store")
        .command_records()
        .expect("records")
        .into_iter()
        .filter_map(|record| record.reply_text)
        .collect()
}

fn seed_two_orphan_records(home: &TempHome, first_provider: &str, second_provider: &str) {
    write_value_record(&home.path, first_provider, "SHARED_ORPHAN", "value-one")
        .expect("seed first orphan");
    write_value_record(&home.path, second_provider, "SHARED_ORPHAN", "value-two")
        .expect("seed second orphan");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b203_b205_delete_loops_continue_after_a_failure() {
    let _log_guard = lock_log_capture().await;
    install_log_capture();
    clear_logs();
    let reconcile_home = TempHome::new("b205-reconcile-goes-on");
    seed_two_orphan_records(&reconcile_home, "provider-a", "provider-b");
    let first = value_record_path(&reconcile_home.path, "provider-a", "SHARED_ORPHAN");
    let second = value_record_path(&reconcile_home.path, "provider-b", "SHARED_ORPHAN");
    fail_value_record_delete("SHARED_ORPHAN", 1);
    let identity = load_or_create_environment_identity(&reconcile_home.path).expect("identity");
    let store = Store::open(state_home::database_path(&reconcile_home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("start goes on");
    assert_eq!(log_event_count("value_record_reconcile_failed"), 1);
    assert_ne!(
        first.exists(),
        second.exists(),
        "the failed delete stopped the other delete"
    );
    system.shutdown().await;
    let delete_home = TempHome::new("b205-delete-all-goes-on");
    seed_two_orphan_records(&delete_home, "provider-c", "provider-d");
    let third = value_record_path(&delete_home.path, "provider-c", "SHARED_ORPHAN");
    let fourth = value_record_path(&delete_home.path, "provider-d", "SHARED_ORPHAN");
    fail_value_record_delete("SHARED_ORPHAN", 1);
    let error = delete_all_value_records(&delete_home.path).expect_err("delete must fail");
    assert_eq!(error, ValueRecordError::DeleteFailed);
    assert_ne!(
        third.exists(),
        fourth.exists(),
        "the failed delete stopped the other delete"
    );
    assert_eq!(
        delete_all_value_records(&delete_home.path).expect("second delete"),
        1
    );
    assert!(!third.exists());
    assert!(!fourth.exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a58_b194_b195_b202_b203_b204_hard_stop_at_four_points() {
    let clock = AdvanceClock::new();
    // Step 1: hard stop after the value record change and before the commit.
    let home = TempHome::new("a58-step1");
    let rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let old_value = unique_name("a58-s1-old");
    let new_value = unique_name("a58-s1-new");
    let outcome = save_settings(
        &rig,
        "cmd-a58-s1",
        settings_with_named_secret(&report, "STEP1_VAR", &old_value),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(rig).await;
    let row_before =
        stored_settings_row(&Store::open(state_home::database_path(&home.path)).expect("store"));
    write_value_record(&home.path, LOCAL_PROVIDER_ID, "STEP1_VAR", &new_value)
        .expect("pre-commit record write");
    fs::remove_file(&report).expect("clear report");
    let restarted = ready_rig_on_home(home, clock.clone());
    wait_report_digest(&report, &digest_hex(new_value.as_bytes()));
    let home = stop_ready(restarted).await;
    assert_eq!(
        stored_settings_row(&Store::open(state_home::database_path(&home.path)).expect("store"),),
        row_before
    );
    for payload in event_payloads(&home) {
        assert!(!payload.contains(&new_value));
    }
    for reply in reply_texts(&home) {
        assert!(!reply.contains(&new_value));
    }

    // Step 2: hard stop after adding a new variable record and before the commit.
    let home = TempHome::new("a58-step2");
    let rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let old_value = unique_name("a58-s2-old");
    let extra_value = unique_name("a58-s2-extra");
    let outcome = save_settings(
        &rig,
        "cmd-a58-s2",
        settings_with_named_secret(&report, "STEP2_VAR", &old_value),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(rig).await;
    write_value_record(&home.path, LOCAL_PROVIDER_ID, "EXTRA_VAR", &extra_value)
        .expect("pre-commit new record write");
    fs::remove_file(&report).expect("clear report");
    let restarted = ready_rig_on_home(home, clock.clone());
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(restarted).await;
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "EXTRA_VAR").expect("extra read"),
        None
    );
    assert!(!value_record_path(&home.path, LOCAL_PROVIDER_ID, "EXTRA_VAR").exists());
    assert!(
        !stored_settings_row(&Store::open(state_home::database_path(&home.path)).expect("store"))
            .expect("settings row")
            .contains("EXTRA_VAR")
    );
    assert!(files_containing(&home.path, &extra_value).is_empty());

    // Step 3: hard stop after the commit and before the value record delete.
    let home = TempHome::new("a58-step3");
    let rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let old_value = unique_name("a58-s3-old");
    let outcome = save_settings(
        &rig,
        "cmd-a58-s3",
        settings_with_named_secret(&report, "STEP3_VAR", &old_value),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(rig).await;
    commit_removal(
        &home,
        &settings_without_secret(&report, "STEP3_VAR"),
        "cmd-a58-s3-remove",
    );
    assert!(value_record_path(&home.path, LOCAL_PROVIDER_ID, "STEP3_VAR").exists());
    fs::remove_file(&report).expect("clear report");
    let restarted = ready_rig_on_home(home, clock.clone());
    wait_report_digest(&report, &digest_hex(b""));
    let home = stop_ready(restarted).await;
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "STEP3_VAR").expect("read"),
        None
    );
    assert!(files_containing(&home.path, &old_value).is_empty());

    // Step 4: hard stop while the server writes the value record.
    let home = TempHome::new("a58-step4");
    let rig = ready_rig_on_home(home, clock.clone());
    let report = rig.home.path.join("agent-report.txt");
    let old_value = unique_name("a58-s4-old");
    let new_value = unique_name("a58-s4-new");
    let outcome = save_settings(
        &rig,
        "cmd-a58-s4",
        settings_with_named_secret(&report, "STEP4_VAR", &old_value),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(rig).await;
    let folder = value_record_path(&home.path, LOCAL_PROVIDER_ID, "STEP4_VAR")
        .parent()
        .expect("value folder")
        .to_path_buf();
    let partial = &new_value[..new_value.len().min(8)];
    fs::write(folder.join(".tmp-a58-half-written"), partial).expect("partial temp record");
    fs::remove_file(&report).expect("clear report");
    let restarted = ready_rig_on_home(home, clock.clone());
    wait_report_digest(&report, &digest_hex(old_value.as_bytes()));
    let home = stop_ready(restarted).await;
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "STEP4_VAR").expect("read"),
        Some(old_value.clone())
    );
    assert!(files_containing(&home.path, partial).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a59_b194_b203_b205_failed_delete_warns_and_clean_stop_cleans() {
    let _log_guard = lock_log_capture().await;
    install_log_capture();
    clear_logs();
    let clock = AdvanceClock::new();
    let rig = ready_rig_on_home(TempHome::new("a59-save"), clock);
    let report = rig.home.path.join("agent-report.txt");
    let outcome = save_settings(
        &rig,
        "cmd-a59-save",
        settings_with_named_secret(&report, "A59_VAR", "a59-secret"),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"a59-secret"));
    clear_logs();
    fail_value_record_delete("A59_VAR", 100);
    fs::remove_file(&report).expect("clear report");
    let outcome = save_settings(
        &rig,
        "cmd-a59-remove",
        settings_without_secret(&report, "A59_VAR"),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b""));
    assert_eq!(log_event_count("value_record_apply_failed"), 1);
    let path = value_record_path(&rig.home.path, LOCAL_PROVIDER_ID, "A59_VAR");
    assert!(path.exists());
    assert_eq!(fs::read_to_string(&path).expect("truncated"), "");
    assert!(files_containing(&rig.home.path, "a59-secret").is_empty());
    fail_value_record_delete("A59_VAR", 0);
    let home = stop_ready(rig).await;
    assert!(!path.exists());
    let _ = home;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a59_b205_orphan_failed_delete_warns_at_start_and_stop() {
    let _log_guard = lock_log_capture().await;
    install_log_capture();
    clear_logs();
    let home = TempHome::new("a59-orphan");
    write_value_record(
        &home.path,
        LOCAL_PROVIDER_ID,
        "A59_ORPHAN",
        "a59-orphan-value",
    )
    .expect("seed orphan");
    fail_value_record_delete("A59_ORPHAN", 2);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("start goes on");
    let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "A59_ORPHAN");
    assert!(path.exists());
    assert_eq!(log_event_count("value_record_reconcile_failed"), 1);
    system.shutdown().await;
    assert!(path.exists());
    assert_eq!(log_event_count("value_record_reconcile_failed"), 2);
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("restart goes on");
    assert!(!path.exists());
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a59_b198_rejected_file_keeps_orphan_record() {
    let home = TempHome::new("a59-rejected");
    drop(Store::open(state_home::database_path(&home.path)).expect("schema"));
    write_value_record(&home.path, LOCAL_PROVIDER_ID, "A59_KEEP", "a59-keep-value")
        .expect("seed orphan");
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    connection
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
            rusqlite::params![
                ENVIRONMENT_SETTING_KIND,
                DISPLAY_NAME_KEY,
                {
                    let payload = Value::Record(vec![(
                        DISPLAY_NAME_KEY.to_string(),
                        Value::Text("a".repeat(65)),
                    )]);
                    write(&payload, VALUE_VERSION).expect("encode name")
                }
            ],
        )
        .expect("seed bad display name");
    drop(connection);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("start");
    let state = system.handle().decision_state().await.expect("state");
    assert!(state.settings_file_rejected());
    let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "A59_KEEP");
    assert!(path.exists());
    system.shutdown().await;
    assert!(path.exists());
}
