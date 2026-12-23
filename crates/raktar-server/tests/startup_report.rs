mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, spawn_ready_reports_in_folder,
    spawn_server_in_folder, unique_secret,
};
use raktar_core::{
    LOCAL_PROVIDER_ID, ProviderCheckResult, RecordProviderCheck, STARTUP_REPORT_CHANGED_EVENT,
    STARTUP_REPORT_KEY, STARTUP_REPORT_KIND, StartupReportRecord,
};
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::command_task::{CommandHandle, CommandSystem};
use raktar_server::environment_parts::{StartupReportView, startup_report};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::startup_paths::record_startup_paths;
use raktar_server::state_home;
use raktar_server::thread_parts::thread_projection;
use raktar_store::{CommandStatus, CommitRequest, EventFilter, NewEvent, Store, TargetKind};

const FIXED_TIME: &str = "2027-01-15T08:00:00Z";

fn start_system(name: &str) -> (TempHome, CommandSystem, PathBuf) {
    let home = TempHome::new(name);
    let start = home.path.join("start");
    fs::create_dir_all(&start).expect("create start folder");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let system = CommandSystem::start(store, identity).expect("start command system");
    (home, system, start)
}

async fn seed_provider(handle: &CommandHandle, result: ProviderCheckResult) {
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: FIXED_TIME.to_string(),
        result,
    };
    handle
        .record_provider_check(input)
        .await
        .expect("record provider check");
}

fn ready_result() -> ProviderCheckResult {
    ProviderCheckResult::CheckSuccess {
        agent_version: None,
        models: None,
    }
}

fn expected_name() -> String {
    "start".to_string()
}

async fn assert_project_state(handle: &CommandHandle, project_id: &str, start: &Path) {
    let state = handle.decision_state().await.expect("decision state");
    let project = state.project(project_id).expect("startup project in state");
    assert_eq!(project.title, expected_name());
    assert_eq!(
        fs::canonicalize(&project.workspace_root).expect("resolve root"),
        fs::canonicalize(start).expect("resolve start")
    );
    assert_eq!(state.projects().len(), 1);
    assert_eq!(state.threads().count(), 1);
}

async fn assert_project_and_thread_records(
    system: &CommandSystem,
    handle: &CommandHandle,
    report: &StartupReportRecord,
    start: &Path,
) {
    let project_id = report.startup_project.as_deref().expect("startup project");
    assert_project_state(handle, project_id, start).await;
    let thread_id = report.startup_thread.as_deref().expect("startup thread");
    let state = handle.decision_state().await.expect("decision state");
    let thread = state.thread(thread_id).expect("startup thread in state");
    assert_eq!(thread.project_id, project_id);
    assert!(!thread.retired);
    assert_eq!(thread.deleted_at, None);
    let projection = thread_projection(&system.store_handle(), thread_id)
        .await
        .expect("thread projection")
        .expect("thread exists");
    assert!(projection.runs.is_empty());
    assert!(projection.items.is_empty());
    assert!(projection.pending_requests.is_empty());
}

async fn assert_report_storage(system: &CommandSystem, report: &StartupReportRecord) {
    let row = system
        .store_handle()
        .read_model_row(STARTUP_REPORT_KIND, STARTUP_REPORT_KEY)
        .await
        .expect("report row")
        .expect("report row exists");
    let stored: StartupReportRecord = raktar_messages::from_text(&row).expect("decode report");
    assert_eq!(&stored, report);
    let events = system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events");
    assert!(
        events
            .iter()
            .any(|event| event.event_type == STARTUP_REPORT_CHANGED_EVENT)
    );
    let view = startup_report(&system.store_handle())
        .await
        .expect("read startup report")
        .expect("startup report view");
    assert_eq!(view, view_of(report));
}

fn view_of(report: &StartupReportRecord) -> StartupReportView {
    StartupReportView {
        start_folder: report.start_folder.clone(),
        start_folder_name: report.start_folder_name.clone(),
        startup_project: report.startup_project.clone(),
        startup_project_created: report.startup_project_created,
        startup_thread: report.startup_thread.clone(),
        startup_thread_created: report.startup_thread_created,
    }
}

fn assert_new_report(report: &StartupReportRecord, start: &Path) {
    assert_eq!(
        fs::canonicalize(&report.start_folder).expect("resolve report start"),
        fs::canonicalize(start).expect("resolve start folder")
    );
    assert_eq!(report.start_folder_name, expected_name());
    assert!(report.startup_project.is_some());
    assert_eq!(report.startup_project_created, Some(true));
    assert!(report.startup_thread.is_some());
    assert_eq!(report.startup_thread_created, Some(true));
}

fn assert_no_startup_paths(report: &StartupReportRecord, start: &Path) {
    assert_eq!(
        fs::canonicalize(&report.start_folder).expect("resolve report start"),
        fs::canonicalize(start).expect("resolve start folder")
    );
    assert_eq!(report.start_folder_name, expected_name());
    assert_eq!(report.startup_project, None);
    assert_eq!(report.startup_project_created, None);
    assert_eq!(report.startup_thread, None);
    assert_eq!(report.startup_thread_created, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b17_b18_command_line_start_creates_startup_project_and_unused_thread() {
    let (home, mut system, start) = start_system("startup-a9-new");
    let handle = system.handle();
    seed_provider(&handle, ready_result()).await;
    let report = record_startup_paths(&handle, &start, true)
        .await
        .expect("record startup paths");
    assert_new_report(&report, &start);
    assert_project_and_thread_records(&system, &handle, &report, &start).await;
    assert_report_storage(&system, &report).await;
    system.shutdown().await;
    drop(home);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b17_b18_command_line_start_with_existing_project_creates_no_new_paths() {
    let (_home, mut system, start) = start_system("startup-a9-existing");
    let handle = system.handle();
    seed_provider(&handle, ready_result()).await;
    let start_text = start.to_string_lossy().into_owned();
    let reply = handle
        .create_project(
            "cmd-existing",
            "project-existing",
            "Existing",
            &start_text,
            false,
        )
        .await
        .expect("create existing project");
    assert!(matches!(
        reply.outcome,
        raktar_server::command_task::CommandOutcome::Accepted { .. }
    ));
    let report = record_startup_paths(&handle, &start, true)
        .await
        .expect("record startup paths");
    assert_eq!(report.startup_project.as_deref(), Some("project-existing"));
    assert_eq!(report.startup_project_created, Some(false));
    assert_eq!(report.startup_thread, None);
    assert_eq!(report.startup_thread_created, None);
    let state = handle.decision_state().await.expect("state");
    assert_eq!(state.projects().len(), 1);
    assert_eq!(state.threads().count(), 0);
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b17_b18_command_line_start_with_disabled_provider_leaves_no_thread() {
    let (_home, mut system, start) = start_system("startup-a9-disabled");
    let handle = system.handle();
    seed_provider(&handle, ProviderCheckResult::Disabled).await;
    let report = record_startup_paths(&handle, &start, true)
        .await
        .expect("record startup paths");
    assert_new_report_for_disabled(&report, &start);
    let state = handle.decision_state().await.expect("state");
    assert_eq!(state.projects().len(), 1);
    assert_eq!(state.threads().count(), 0);
    assert_report_storage(&system, &report).await;
    system.shutdown().await;
}

fn assert_new_report_for_disabled(report: &StartupReportRecord, start: &Path) {
    assert_eq!(
        fs::canonicalize(&report.start_folder).expect("resolve report start"),
        fs::canonicalize(start).expect("resolve start folder")
    );
    assert_eq!(report.start_folder_name, expected_name());
    assert!(report.startup_project.is_some());
    assert_eq!(report.startup_project_created, Some(true));
    assert_eq!(report.startup_thread, None);
    assert_eq!(report.startup_thread_created, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b166_startup_report_is_rebuilt_from_the_event_log() {
    let (home, mut system, start) = start_system("startup-replay");
    let handle = system.handle();
    seed_provider(&handle, ready_result()).await;
    let report = record_startup_paths(&handle, &start, true)
        .await
        .expect("record startup paths");
    system.shutdown().await;
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut reopened = CommandSystem::start(store, identity).expect("reopen command system");
    let view = startup_report(&reopened.store_handle())
        .await
        .expect("read startup report")
        .expect("startup report view");
    assert_eq!(view, view_of(&report));
    let events = reopened
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events");
    assert!(
        events
            .iter()
            .any(|event| event.event_type == STARTUP_REPORT_CHANGED_EVENT)
    );
    reopened.shutdown().await;
}

#[test]
fn a12_b28_desktop_start_records_report_with_no_startup_project_or_thread() {
    let home = TempHome::new("startup-a12");
    let start = home.path.join("start");
    fs::create_dir_all(&start).expect("create start folder");
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("startup-a12");
    let token = derive_token(&secret);
    let (process, _, _) =
        spawn_ready_reports_in_folder(&home.path, Some(&start), "127.0.0.1", port, &secret, &token);
    let _ = process.finish();
    let report = stored_report(&home);
    assert_no_startup_paths(&report, &start);
    assert_eq!(stored_catalog_row_count(&home), 0);
}

#[test]
fn a12_b28_closed_stdin_start_writes_report_with_no_startup_paths() {
    let home = TempHome::new("startup-closed-stdin");
    let start = home.path.join("start");
    fs::create_dir_all(&start).expect("create start folder");
    let key = default_state_home_env_key();
    let base = home.path.to_str().expect("home text");
    let process = spawn_server_in_folder(None, &[(key, base)], Some(&start));
    let ready_log = process.wait_for_stderr_line("server_ready", WAIT_TIMEOUT);
    assert!(ready_log.contains("server_ready"));
    let _ = process.finish();
    let state_home = home.path.join(state_home::DEFAULT_STATE_HOME_FOLDER);
    let report = stored_report_at(&state_home);
    assert_no_startup_paths(&report, &start);
    assert_eq!(stored_catalog_row_count_at(&state_home), 0);
}

fn default_state_home_env_key() -> &'static str {
    if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    }
}

fn seed_bad_startup_report(home: &TempHome) {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let request = CommitRequest {
        command_id: "cmd-bad-report".to_string(),
        target_kind: TargetKind::Project,
        target: "seed".to_string(),
        target_stream: "environment:seed".to_string(),
        command_name: "seed-bad-report".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![bad_report_event()],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("seed bad startup report");
}

fn bad_report_event() -> NewEvent {
    let event = Event {
        event_sequence: 0,
        event_id: "evt-bad-report".to_string(),
        command_id: Some("cmd-bad-report".to_string()),
        stream: "environment:seed".to_string(),
        stream_position: 1,
        event_type: STARTUP_REPORT_CHANGED_EVENT.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Text("not a report".to_string()),
    };
    let payload = to_text(&event).expect("encode bad report event");
    NewEvent {
        event_id: "evt-bad-report".to_string(),
        stream: "environment:seed".to_string(),
        stream_position: 1,
        event_type: STARTUP_REPORT_CHANGED_EVENT.to_string(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload,
        schema_version: i64::try_from(VALUE_VERSION).expect("version"),
    }
}

#[test]
fn b166_startup_report_that_does_not_decode_does_not_stop_server_start() {
    let home = TempHome::new("startup-bad-report");
    let start = home.path.join("start");
    fs::create_dir_all(&start).expect("create start folder");
    seed_bad_startup_report(&home);
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("startup-bad-report");
    let token = derive_token(&secret);
    let (process, _, _) =
        spawn_ready_reports_in_folder(&home.path, Some(&start), "127.0.0.1", port, &secret, &token);
    let _ = process.finish();
}

// macOS rejects invalid UTF-8 file names, so the folder cannot exist there.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn b28_start_folder_with_invalid_utf8_name_starts_with_lossy_text() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let home = TempHome::new("startup-lossy-name");
    let name = OsString::from_vec(b"bad-\xFF-folder".to_vec());
    let start = home.path.join(&name);
    fs::create_dir_all(&start).expect("create start folder");
    let key = default_state_home_env_key();
    let base = home.path.to_str().expect("home text");
    let process = spawn_server_in_folder(None, &[(key, base)], Some(&start));
    process.wait_for_stderr_line("server_ready", WAIT_TIMEOUT);
    let _ = process.finish();
    let state_home = home.path.join(state_home::DEFAULT_STATE_HOME_FOLDER);
    let report = stored_report_at(&state_home);
    assert!(report.start_folder.contains('\u{FFFD}'));
    assert_eq!(
        report.start_folder_name,
        name.to_string_lossy().into_owned()
    );
}

fn stored_report(home: &TempHome) -> StartupReportRecord {
    stored_report_at(&home.path)
}

fn stored_report_at(state_home: &Path) -> StartupReportRecord {
    let connection =
        rusqlite::Connection::open(state_home::database_path(state_home)).expect("open db");
    let text: String = connection
        .query_row(
            "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2",
            rusqlite::params![STARTUP_REPORT_KIND, STARTUP_REPORT_KEY],
            |row| row.get(0),
        )
        .expect("startup report row");
    raktar_messages::from_text(&text).expect("decode startup report")
}

fn stored_catalog_row_count(home: &TempHome) -> i64 {
    stored_catalog_row_count_at(&home.path)
}

fn stored_catalog_row_count_at(state_home: &Path) -> i64 {
    let connection =
        rusqlite::Connection::open(state_home::database_path(state_home)).expect("open db");
    connection
        .query_row(
            "SELECT COUNT(*) FROM read_models WHERE kind IN (?1, ?2)",
            rusqlite::params![
                raktar_core::PROJECT_RECORD_KIND,
                raktar_core::THREAD_RECORD_KIND
            ],
            |row| row.get(0),
        )
        .expect("catalog row count")
}
