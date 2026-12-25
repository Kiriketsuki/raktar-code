use std::fs;
use std::time::Duration;

use crate::common::TempHome;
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
use raktar_server::value_records::{read_value_record, value_record_path};
use raktar_store::{
    CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, StoreOptions, TargetKind,
};

use super::support::{files_containing, lock_log_capture, plain_settings};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f8_e27_unreadable_value_record_can_be_replaced_by_save() {
    let home = TempHome::new("sensitive-f8-unreadable");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("command system");
    let handle = system.handle();
    let mut first = plain_settings("agent", &[]);
    first.environment.push(LocalAgentEnvironmentVariable {
        name: "UNREADABLE_VAR".to_string(),
        value: "old-unreadable-value".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = handle
        .save_local_agent_settings("cmd-f8-first", first)
        .await
        .expect("first save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    let value_path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "UNREADABLE_VAR");
    #[cfg(windows)]
    let lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0004)
            .open(&value_path)
            .expect("lock value record")
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&value_path, fs::Permissions::from_mode(0o000))
            .expect("deny read on value record");
    }
    assert!(fs::read(&value_path).is_err(), "record must be unreadable");
    let mut replacement = plain_settings("agent", &[]);
    replacement.environment.push(LocalAgentEnvironmentVariable {
        name: "UNREADABLE_VAR".to_string(),
        value: "new-readable-value".to_string(),
        sensitive: true,
        redacted: false,
    });
    let outcome = handle
        .save_local_agent_settings("cmd-f8-replace", replacement)
        .await
        .expect("replace unreadable record");
    let saved = match outcome {
        SettingsSaveOutcome::Saved(saved) => saved,
        other => panic!("save must replace unreadable record: {other:?}"),
    };
    assert!(saved.environment[0].redacted);
    #[cfg(windows)]
    drop(lock);
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, "UNREADABLE_VAR").expect("read"),
        Some("new-readable-value".to_string())
    );
    let folder = value_record_path(&home.path, LOCAL_PROVIDER_ID, "UNREADABLE_VAR")
        .parent()
        .expect("value folder")
        .to_path_buf();
    let leftovers: Vec<String> = fs::read_dir(&folder)
        .expect("value folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temp backup left: {leftovers:?}");
    drop(handle);
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f10_pending_scrub_marker_finishes_on_start_and_clean_stop() {
    let home = TempHome::new("sensitive-f10-marker");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let db_path = state_home::database_path(&home.path);
    {
        let mut store = Store::open(&db_path).expect("store");
        store
            .set_data_migration_done("free-space-scrub-pending", true)
            .expect("mark pending");
    }
    let store = Store::open(&db_path).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("start");
    assert_eq!(scrub_marker_count(&db_path), 0);
    {
        let connection = rusqlite::Connection::open(&db_path).expect("raw db");
        connection
            .busy_timeout(Duration::from_secs(10))
            .expect("busy timeout");
        connection
            .execute(
                "INSERT OR IGNORE INTO data_migrations (name) VALUES (?1)",
                rusqlite::params!["free-space-scrub-pending"],
            )
            .expect("mark pending during run");
    }
    system.shutdown().await;
    assert_eq!(scrub_marker_count(&db_path), 0);
}

fn scrub_marker_count(db_path: &std::path::Path) -> i64 {
    let connection = rusqlite::Connection::open(db_path).expect("raw db");
    connection
        .query_row(
            "SELECT COUNT(*) FROM data_migrations WHERE name = ?1",
            rusqlite::params!["free-space-scrub-pending"],
            |row| row.get(0),
        )
        .expect("marker count")
}

fn seed_bad_display_name(home: &TempHome) {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    let payload = Value::Record(vec![(
        DISPLAY_NAME_KEY.to_string(),
        Value::Text("a".repeat(65)),
    )]);
    let text = write(&payload, VALUE_VERSION).expect("encode name");
    connection
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, text],
        )
        .expect("seed bad display name");
}

fn reset_settings_with_record() -> LocalAgentSettings {
    let mut settings = plain_settings("agent", &[]);
    settings.environment.push(LocalAgentEnvironmentVariable {
        name: "A55_RESET_VAR".to_string(),
        value: "reset-secret".to_string(),
        sensitive: true,
        redacted: false,
    });
    settings
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b198_reset_deletes_value_records() {
    let home = TempHome::new("a55-reset-delete");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("start");
    let handle = system.handle();
    let outcome = handle
        .save_local_agent_settings("cmd-a55-reset-save", reset_settings_with_record())
        .await
        .expect("save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    drop(handle);
    system.shutdown().await;
    let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "A55_RESET_VAR");
    assert!(path.exists());
    seed_bad_display_name(&home);
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut rejected = CommandSystem::start(store, identity).expect("rejected start");
    assert!(
        rejected
            .handle()
            .decision_state()
            .await
            .expect("state")
            .settings_file_rejected()
    );
    assert!(path.exists());
    rejected
        .handle()
        .reset_server_settings("cmd-a55-reset")
        .await
        .expect("reset");
    assert!(
        !rejected
            .handle()
            .decision_state()
            .await
            .expect("state")
            .settings_file_rejected()
    );
    assert!(!path.exists());
    rejected.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b198_failed_reset_keeps_value_records() {
    let home = TempHome::new("a55-reset-fail");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("start");
    let handle = system.handle();
    let outcome = handle
        .save_local_agent_settings("cmd-a55-reset-save", reset_settings_with_record())
        .await
        .expect("save");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    drop(handle);
    system.shutdown().await;
    let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "A55_RESET_VAR");
    seed_bad_display_name(&home);
    let options = StoreOptions {
        busy_timeout: Duration::from_millis(100),
    };
    let store =
        Store::open_with_options(state_home::database_path(&home.path), options).expect("store");
    let mut rejected = CommandSystem::start(store, identity).expect("rejected start");
    let handle = rejected.handle();
    let blocker =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    let error = handle
        .reset_server_settings("cmd-a55-reset")
        .await
        .expect_err("reset must fail");
    assert_eq!(error.tag(), "busy");
    assert!(path.exists());
    assert!(
        rejected
            .handle()
            .decision_state()
            .await
            .expect("state")
            .settings_file_rejected()
    );
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(handle);
    rejected.shutdown().await;
}

#[test]
fn f1_value_record_paths_are_case_unique_and_never_device_names() {
    let home = TempHome::new("sensitive-f1-paths");
    let token = value_record_path(&home.path, LOCAL_PROVIDER_ID, "Token");
    let upper = value_record_path(&home.path, LOCAL_PROVIDER_ID, "TOKEN");
    let token_name = token
        .file_name()
        .and_then(|name| name.to_str())
        .expect("Token file name")
        .to_lowercase();
    let upper_name = upper
        .file_name()
        .and_then(|name| name.to_str())
        .expect("TOKEN file name")
        .to_lowercase();
    assert_ne!(token, upper);
    assert_ne!(token_name, upper_name);
    let mut devices: Vec<String> = ["con", "prn", "aux", "nul"]
        .into_iter()
        .map(str::to_string)
        .collect();
    for number in 1..=9 {
        devices.push(format!("com{number}"));
        devices.push(format!("lpt{number}"));
    }
    for variable in ["NUL", "CON", "AUX", "PRN", "COM1", "LPT9"] {
        let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, variable);
        let stem = path
            .file_stem()
            .and_then(|name| name.to_str())
            .expect("record stem")
            .to_lowercase();
        assert!(!devices.contains(&stem), "device name for {variable}");
    }
    let long = "A".repeat(128);
    let file_name = value_record_path(&home.path, LOCAL_PROVIDER_ID, &long)
        .file_name()
        .and_then(|name| name.to_str())
        .expect("long file name")
        .len();
    assert!(file_name <= 255, "file name too long: {file_name}");
}

#[test]
fn f1_value_record_folders_use_the_case_safe_form() {
    let home = TempHome::new("sensitive-f1-folders");
    let token = value_record_path(&home.path, "ProviderA", "VAR");
    let lower = value_record_path(&home.path, "providera", "VAR");
    let token_folder = token
        .parent()
        .and_then(|folder| folder.file_name())
        .and_then(|name| name.to_str())
        .expect("token folder name");
    let lower_folder = lower
        .parent()
        .and_then(|folder| folder.file_name())
        .and_then(|name| name.to_str())
        .expect("lower folder name");
    assert_ne!(token_folder, lower_folder);
    assert_ne!(token_folder.to_lowercase(), lower_folder.to_lowercase());
    assert!(token_folder.starts_with("v-"));
    assert_eq!(token_folder, token_folder.to_lowercase());
    assert!(
        token_folder[2..]
            .chars()
            .all(|character| character.is_ascii_lowercase() || ('2'..='7').contains(&character)),
        "folder name is not lower-case base32: {token_folder}"
    );
    assert!(token.starts_with(home.path.join("sensitive-values")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f2_reconcile_start_failure_does_not_stop_start() {
    let _log_guard = lock_log_capture().await;
    let home = TempHome::new("sensitive-f2-reconcile");
    raktar_server::value_records::write_value_record(
        &home.path,
        LOCAL_PROVIDER_ID,
        "ORPHAN_START_VAR",
        "orphan-start-value",
    )
    .expect("seed orphan");
    raktar_server::value_records::fail_value_record_delete("ORPHAN_START_VAR", 1);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("store");
    let mut system = CommandSystem::start(store, identity).expect("start must continue");
    let path = value_record_path(&home.path, LOCAL_PROVIDER_ID, "ORPHAN_START_VAR");
    assert!(path.exists(), "orphan delete failed at start");
    system.shutdown().await;
    assert!(!path.exists(), "clean stop must remove the orphan");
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
    let _log_guard = lock_log_capture().await;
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
            record_text: encode_local_agent_settings_record(&empty).expect("settings"),
            thread_id: None,
            place: None,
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
