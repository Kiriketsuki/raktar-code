mod common;

use std::fs;
use std::time::Duration;

use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    PROVIDER_ID_MAX_CHARS, ProviderCheckResult, RecordProviderCheck, WORK_STYLE_NORMAL,
};
use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings, to_text};
use raktar_server::command_task::{
    CommandHandle, CommandOutcome, CommandSystem, CreateThreadInput, SettingsSaveOutcome,
    ThreadCreateOutcome,
};
use raktar_server::environment_parts::{
    LocalAgentSettingsView, local_agent_settings, read_server_settings,
};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::value_records::read_value_record;
use raktar_store::{EventFilter, Store, StoredEvent};

const FIXED_TIME: &str = "2027-01-15T08:00:00Z";
const DEFAULT_MODEL: &str = "default";
const AGENT_EXECUTABLE: &str = "agent";
const VALID_DISPLAY_NAME: &str = "Team Environment";
const PLAIN_VAR_NAME: &str = "PLAIN_VAR";
const PLAIN_VAR_VALUE: &str = "keep-plain";
const API_TOKEN_NAME: &str = "API_TOKEN";
const API_TOKEN_VALUE: &str = "secret-token-value";
const SECRET_KEY_NAME: &str = "SECRET_KEY";
const SECRET_KEY_VALUE: &str = "top-secret-value";
const INVALID_ENV_NAMES: [&str; 2] = ["1INVALID-NAME", "BAD=NAME"];
const INVALID_LOCAL_AGENT_SETTINGS_TAG: &str = "invalid-local-agent-settings";
const RAW_BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const UPSERT_READ_MODEL_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";
const SELECT_READ_MODEL_ROW: &str =
    "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";
const SELECT_READ_MODEL_KIND_ROWS: &str =
    "SELECT \"key\", record_text FROM read_models WHERE kind = ?1 ORDER BY \"key\" ASC";

fn raw_connection(home: &TempHome) -> rusqlite::Connection {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("open raw db");
    connection
        .busy_timeout(RAW_BUSY_TIMEOUT)
        .expect("set busy timeout");
    connection
}

fn upsert_row(home: &TempHome, kind: &str, key: &str, record_text: &str) {
    raw_connection(home)
        .execute(
            UPSERT_READ_MODEL_ROW,
            rusqlite::params![kind, key, record_text],
        )
        .expect("upsert read model row");
}

fn read_row(home: &TempHome, kind: &str, key: &str) -> String {
    raw_connection(home)
        .query_row(SELECT_READ_MODEL_ROW, rusqlite::params![kind, key], |row| {
            row.get(0)
        })
        .expect("read model row")
}

fn read_kind_rows(home: &TempHome, kind: &str) -> Vec<(String, String)> {
    let connection = raw_connection(home);
    let mut statement = connection
        .prepare(SELECT_READ_MODEL_KIND_ROWS)
        .expect("prepare kind rows");
    let rows = statement
        .query_map(rusqlite::params![kind], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .expect("query kind rows");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("collect kind rows")
}

async fn start_system(home: &TempHome) -> CommandSystem {
    let identity = load_or_create_environment_identity(&home.path).expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    CommandSystem::start(store, identity).expect("start command system")
}

fn env_var(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted: false,
    }
}

fn settings_with_env(environment: Vec<LocalAgentEnvironmentVariable>) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: AGENT_EXECUTABLE.to_string(),
        arguments: Vec::new(),
        environment,
    }
}

async fn save_settings(
    handle: &CommandHandle,
    command_id: &str,
    settings: LocalAgentSettings,
) -> SettingsSaveOutcome {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.save_local_agent_settings(command_id, settings),
    )
    .await
    .expect("save settings timeout")
    .expect("save settings result")
}

async fn read_all_events(handle: &CommandHandle) -> Vec<StoredEvent> {
    tokio::time::timeout(WAIT_TIMEOUT, handle.read_events(EventFilter::default()))
        .await
        .expect("read events timeout")
        .expect("read events")
}

async fn seed_ready_provider(handle: &CommandHandle) {
    let check = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: FIXED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    handle
        .record_provider_check(check)
        .await
        .expect("seed provider");
}

async fn seed_non_settings_events(home: &TempHome, handle: &CommandHandle) {
    let work_folder = home.path.join("work");
    fs::create_dir_all(&work_folder).expect("create work folder");
    seed_ready_provider(handle).await;
    let project = handle
        .create_project(
            "cmd-project",
            "project-1",
            "Project",
            &work_folder.to_string_lossy(),
            false,
        )
        .await
        .expect("create project");
    assert!(matches!(project.outcome, CommandOutcome::Accepted { .. }));
    let thread = handle
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some("thread-1"),
            project_id: "project-1",
            title: "Initial thread",
            provider: LOCAL_PROVIDER_ID,
            model: DEFAULT_MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create thread");
    assert!(matches!(
        thread.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
    let display = handle
        .save_server_settings("cmd-display", Some(VALID_DISPLAY_NAME))
        .await
        .expect("save display name");
    assert!(matches!(display.outcome, CommandOutcome::Accepted { .. }));
    let rename = handle
        .rename_thread("cmd-rename", "thread-1", "Renamed thread")
        .await
        .expect("rename thread");
    assert!(matches!(rename.outcome, CommandOutcome::Accepted { .. }));
}

fn event_snapshot(events: &[StoredEvent]) -> Vec<(i64, String, String)> {
    events
        .iter()
        .map(|event| (event.seq, event.event_type.clone(), event.payload.clone()))
        .collect()
}

fn assert_scrubbed_events(
    before: &[(i64, String, String)],
    after: &[(i64, String, String)],
    old_settings_seq: i64,
) {
    assert_eq!(after.len(), before.len() + 1);
    for entry in before {
        let current = after
            .iter()
            .find(|(after_seq, _, _)| *after_seq == entry.0)
            .expect("earlier event must remain");
        if entry.0 == old_settings_seq {
            assert_eq!(current.1, LOCAL_AGENT_SETTINGS_SAVED_EVENT);
            assert!(!current.2.contains(API_TOKEN_VALUE));
            assert!(current.2.contains(PLAIN_VAR_VALUE));
        } else {
            assert_eq!(current, entry);
        }
    }
    let newest = after.last().expect("new settings event exists");
    assert_eq!(newest.1, LOCAL_AGENT_SETTINGS_SAVED_EVENT);
    assert!(!newest.2.contains(API_TOKEN_VALUE));
    assert!(newest.2.contains(PLAIN_VAR_VALUE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec03_a21_03_sensitive_scrub_preserves_event_count_and_other_events() {
    let home = TempHome::new("proof-03-a21-03");
    let mut system = start_system(&home).await;
    let handle = system.handle();
    seed_non_settings_events(&home, &handle).await;

    let plain_settings = settings_with_env(vec![
        env_var(PLAIN_VAR_NAME, PLAIN_VAR_VALUE, false),
        env_var(API_TOKEN_NAME, API_TOKEN_VALUE, false),
    ]);
    assert!(matches!(
        save_settings(&handle, "cmd-settings-plain", plain_settings).await,
        SettingsSaveOutcome::Saved(_)
    ));

    let before = event_snapshot(&read_all_events(&handle).await);
    let old_settings = before
        .iter()
        .find(|(_, event_type, _)| event_type == LOCAL_AGENT_SETTINGS_SAVED_EVENT)
        .expect("settings event before scrub");
    assert!(old_settings.2.contains(PLAIN_VAR_VALUE));
    assert!(old_settings.2.contains(API_TOKEN_VALUE));

    let sensitive_settings = settings_with_env(vec![
        env_var(PLAIN_VAR_NAME, PLAIN_VAR_VALUE, false),
        env_var(API_TOKEN_NAME, API_TOKEN_VALUE, true),
    ]);
    assert!(matches!(
        save_settings(&handle, "cmd-settings-sensitive", sensitive_settings).await,
        SettingsSaveOutcome::Saved(_)
    ));

    let after = event_snapshot(&read_all_events(&handle).await);
    assert_scrubbed_events(&before, &after, old_settings.0);
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, API_TOKEN_NAME).expect("read secret"),
        Some(API_TOKEN_VALUE.to_string())
    );
    system.shutdown().await;
}

async fn assert_rejected_defaults(system: &CommandSystem, valid_settings: LocalAgentSettings) {
    let handle = system.handle();
    let state = handle.decision_state().await.expect("decision state");
    assert!(state.settings_file_rejected());

    let server_settings = read_server_settings(&system.store_handle())
        .await
        .expect("server settings view");
    assert_eq!(server_settings.display_name, "");
    assert_eq!(
        server_settings
            .problem
            .as_ref()
            .map(|problem| problem.kind.as_str()),
        Some(raktar_wire::SETTINGS_FILE_REJECTED)
    );
    assert!(
        local_agent_settings(&system.store_handle())
            .await
            .expect("local agent settings view")
            .is_empty()
    );
    let settings_save = save_settings(&handle, "cmd-settings-rejected", valid_settings).await;
    let SettingsSaveOutcome::Rejected(settings_rejection) = settings_save else {
        panic!("settings save must be rejected");
    };
    assert_eq!(settings_rejection.tag, raktar_wire::SETTINGS_FILE_REJECTED);

    let display_save = handle
        .save_server_settings("cmd-display-rejected", Some("Blocked Name"))
        .await
        .expect("display save reply");
    let CommandOutcome::Rejected { rejection, .. } = display_save.outcome else {
        panic!("display save must be rejected");
    };
    assert_eq!(rejection.tag, raktar_wire::SETTINGS_FILE_REJECTED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a48_13_overlong_provider_id_rejects_file_and_keeps_rows() {
    let home = TempHome::new("proof-05-a48-13");
    let valid_settings = settings_with_env(vec![env_var(PLAIN_VAR_NAME, PLAIN_VAR_VALUE, false)]);
    let mut system = start_system(&home).await;
    let display = system
        .handle()
        .save_server_settings("cmd-display-ok", Some(VALID_DISPLAY_NAME))
        .await
        .expect("save display name");
    assert!(matches!(display.outcome, CommandOutcome::Accepted { .. }));
    assert!(matches!(
        save_settings(&system.handle(), "cmd-settings-ok", valid_settings.clone()).await,
        SettingsSaveOutcome::Saved(_)
    ));
    system.shutdown().await;

    let overlong_id = "a".repeat(PROVIDER_ID_MAX_CHARS + 1);
    let encoded_settings = to_text(&valid_settings).expect("encode valid settings");
    upsert_row(
        &home,
        LOCAL_AGENT_SETTINGS_KIND,
        &overlong_id,
        &encoded_settings,
    );
    let settings_rows_before = read_kind_rows(&home, LOCAL_AGENT_SETTINGS_KIND);
    assert_eq!(settings_rows_before.len(), 2);
    let display_row_before = read_row(&home, ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY);

    let mut restarted = start_system(&home).await;
    assert_rejected_defaults(&restarted, valid_settings).await;
    restarted.shutdown().await;

    assert_eq!(
        read_kind_rows(&home, LOCAL_AGENT_SETTINGS_KIND),
        settings_rows_before
    );
    assert_eq!(
        read_row(&home, ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY),
        display_row_before
    );
}

async fn assert_saved_settings_unchanged(
    home: &TempHome,
    system: &CommandSystem,
    row_before: &str,
    view_before: &[LocalAgentSettingsView],
    events_before: &[StoredEvent],
) {
    assert_eq!(
        read_row(home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID),
        row_before
    );
    assert_eq!(
        local_agent_settings(&system.store_handle())
            .await
            .expect("settings view after"),
        view_before
    );
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, SECRET_KEY_NAME)
            .expect("read secret after"),
        Some(SECRET_KEY_VALUE.to_string())
    );
    assert_eq!(read_all_events(&system.handle()).await, events_before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec06_a15_02_invalid_env_name_keeps_saved_settings_and_secret() {
    let home = TempHome::new("proof-06-a15-02");
    let mut system = start_system(&home).await;
    let handle = system.handle();
    let valid_settings = settings_with_env(vec![
        env_var(PLAIN_VAR_NAME, PLAIN_VAR_VALUE, false),
        env_var(SECRET_KEY_NAME, SECRET_KEY_VALUE, true),
    ]);
    assert!(matches!(
        save_settings(&handle, "cmd-valid", valid_settings).await,
        SettingsSaveOutcome::Saved(_)
    ));

    let row_before = read_row(&home, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID);
    let view_before = local_agent_settings(&system.store_handle())
        .await
        .expect("settings view before");
    let events_before = read_all_events(&handle).await;
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, SECRET_KEY_NAME).expect("read secret"),
        Some(SECRET_KEY_VALUE.to_string())
    );

    for (index, bad_name) in INVALID_ENV_NAMES.into_iter().enumerate() {
        let bad_settings = settings_with_env(vec![
            env_var(PLAIN_VAR_NAME, "changed-plain", false),
            env_var(bad_name, "bad-value", false),
        ]);
        let command_id = format!("cmd-invalid-{index}");
        let outcome = save_settings(&handle, &command_id, bad_settings).await;
        let SettingsSaveOutcome::Rejected(rejection) = outcome else {
            panic!("invalid environment variable name must be rejected");
        };
        assert_eq!(rejection.tag, INVALID_LOCAL_AGENT_SETTINGS_TAG);
        assert_saved_settings_unchanged(&home, &system, &row_before, &view_before, &events_before)
            .await;
    }
    system.shutdown().await;
}
