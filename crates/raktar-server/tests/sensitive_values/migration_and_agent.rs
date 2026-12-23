use std::fs;
use std::time::Duration;

use crate::common::{TempHome, WAIT_TIMEOUT, free_loopback_port, parse_logs, spawn_ready};
use crate::ready_check_support::{
    AdvanceClock, base_config, follow_up, start_rig, wait_for_record,
};
use raktar_core::{DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_PROVIDER_ID};
use raktar_messages::{LocalAgentEnvironmentVariable, ProviderStatus, VALUE_VERSION, Value, write};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::environment_parts::{local_agent_settings, read_server_settings};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::value_records::{delete_value_record, read_value_record, value_record_path};
use raktar_store::{EventFilter, Store, StoreOptions};

use super::support::{
    digest_hex, files_containing, helper_settings, plain_settings, ready_rig_on_home,
    save_settings, seed_old_store, settings_with_named_secret, settings_with_secret, stored_events,
    stored_replies, stored_settings_row, wait_check_finished, wait_report_digest,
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
async fn f1_case_rename_pair_and_nul_values_reach_agent_and_records() {
    let clock = AdvanceClock::new();
    let mut rig = start_rig(
        "sensitive-f1-names",
        clock.clone(),
        base_config(clock.clone()),
    )
    .await;
    let report = rig.home.path.join("agent-report.txt");
    let outcome = save_settings(
        &rig,
        "cmd-f1-token",
        settings_with_named_secret(&report, "Token", "case-old"),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"case-old"));
    let outcome = save_settings(
        &rig,
        "cmd-f1-upper",
        settings_with_named_secret(&report, "TOKEN", "case-new"),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"case-new"));
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "Token").expect("Token"),
        None
    );
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "TOKEN").expect("TOKEN"),
        Some("case-new".to_string())
    );
    let mut pair = helper_settings(&report);
    pair.environment.push(LocalAgentEnvironmentVariable {
        name: crate::TARGET_NAME_ENV.to_string(),
        value: "Token".to_string(),
        sensitive: false,
        redacted: false,
    });
    pair.environment.push(LocalAgentEnvironmentVariable {
        name: "Token".to_string(),
        value: "pair-lower".to_string(),
        sensitive: true,
        redacted: false,
    });
    pair.environment.push(LocalAgentEnvironmentVariable {
        name: "TOKEN".to_string(),
        value: "pair-upper".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = save_settings(&rig, "cmd-f1-pair", pair).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"pair-lower"));
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "Token").expect("Token"),
        Some("pair-lower".to_string())
    );
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "TOKEN").expect("TOKEN"),
        Some("pair-upper".to_string())
    );
    let outcome = save_settings(
        &rig,
        "cmd-f1-nul",
        settings_with_named_secret(&report, "NUL", "nul-secret"),
    )
    .await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(b"nul-secret"));
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "NUL").expect("NUL"),
        Some("nul-secret".to_string())
    );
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
