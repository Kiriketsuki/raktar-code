mod common;
mod provider_worker_support;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use common::http::{send_command, start_session};
#[cfg(windows)]
use common::process::process_alive;
use common::process::{
    processes_with_marker, wait_child_exit, wait_no_processes_with_marker, wait_process_gone,
};
#[cfg(windows)]
use common::spawn_ready_reports_in_folder_with_env;
use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, launch_line, listener_bind_failed,
    owner_record, spawn_ready, unique_secret,
};
use provider_worker_support::{agent_settings, args, fake_agent_path};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_NOTICE, Command as CoreCommand, CreateProject,
    CreateThread, DecisionState, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, RESTART_NOTICE_TEXT, RUN_RECORD_KIND, RecordProviderCheck,
    SaveLocalAgentSettings, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_RUNNING, WORK_STYLE_NORMAL, apply, decide, decide_save_local_agent_settings,
    read_activity_item_record, read_run_record, record_provider_check, thread_stream,
};
use raktar_messages::{
    ActivityItemRecord, Event, LocalAgentSettings, ReadModelChange as MessageChange,
    Value as MessageValue, record_field, to_text,
};
use raktar_server::error::EXIT_STARTUP_FAILURE;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};
use raktar_wire::SEND_MESSAGE;
use serde_json::Value as JsonValue;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MESSAGE_ID: &str = "message-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const WORKSPACE_FOLDER: &str = "workspace";
const REQUEST_LOG_NAME: &str = "requests-orphan.txt";
const LAUNCH_FILE_NAME: &str = "launch-message.json";
const STDERR_LOG_NAME: &str = "server-stderr.log";
const STOP_WAIT: Duration = Duration::from_secs(12);
const FORCED_STOP_WAIT: Duration = WAIT_TIMEOUT;
const AGENT_WAIT: Duration = WAIT_TIMEOUT;
const LOG_POLL: Duration = Duration::from_millis(20);
const AGENT_MODELS: &[&str] = &["--models", "a=Alpha,b=Beta"];
const DESKTOP_PARENT_EXAMPLE: &str = "desktop_parent";
#[cfg(windows)]
const SUSPENDED_SPAWN_MARKER_EXTENSION: &str = "suspended";
#[cfg(windows)]
const SUSPENDED_SPAWN_RELEASE_NAME: &str = "suspended-spawn-release";

fn server_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_raktar-server"))
}

fn desktop_parent_binary() -> PathBuf {
    let server = server_binary();
    let profile = server.parent().expect("server profile folder");
    let helper = profile.join("examples").join(format!(
        "{DESKTOP_PARENT_EXAMPLE}{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        helper.is_file(),
        "missing desktop parent helper binary at {}",
        helper.display()
    );
    helper
}

fn spawn_desktop_parent(home: &TempHome) -> (Child, u32, u16, String) {
    let secret = unique_secret("orphan-secret");
    let token = derive_token(&secret);
    let mut port = free_loopback_port("127.0.0.1");
    for attempt in 1..=common::MAX_START_ATTEMPTS {
        let launch_file = home.path.join(format!("{LAUNCH_FILE_NAME}-{attempt}"));
        let line = launch_line(&home.path, "127.0.0.1", port, &secret, &token);
        fs::write(&launch_file, line).expect("write launch message");
        let mut child = Command::new(desktop_parent_binary())
            .arg(server_binary())
            .arg(&launch_file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn desktop parent");
        let stdout = child.stdout.take().expect("parent stdout piped");
        let stderr = child.stderr.take().expect("parent stderr piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line);
            let _ = sender.send(result.map(|_| line));
        });
        let stderr_lines = Arc::new(Mutex::new(Vec::new()));
        let reader_lines = Arc::clone(&stderr_lines);
        let stderr_thread = thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if let Ok(mut lines) = reader_lines.lock() {
                    lines.push(line);
                }
            }
        });
        let ready = receiver.recv_timeout(WAIT_TIMEOUT);
        if matches!(&ready, Ok(Ok(line)) if line.trim() == "ready") {
            let record = owner_record(&home.path);
            let server_pid = record["process_id"]
                .as_u64()
                .expect("owner process id")
                .try_into()
                .expect("process id fits u32");
            let port = record["port"]
                .as_u64()
                .expect("owner port")
                .try_into()
                .expect("port fits u16");
            return (child, server_pid, port, token);
        }
        let timed_out = ready.is_err();
        let _ = child.kill();
        let _ = child.wait();
        if !timed_out {
            let _ = stderr_thread.join();
        }
        let lines = stderr_lines
            .lock()
            .map(|lines| lines.clone())
            .unwrap_or_default();
        if !timed_out && listener_bind_failed(&lines) && attempt < common::MAX_START_ATTEMPTS {
            port = free_loopback_port("127.0.0.1");
            continue;
        }
        panic!("desktop parent did not report readiness: {:?}", lines);
    }
    unreachable!("bounded start attempts return or panic")
}

fn kill_desktop_parent(mut parent: Child) {
    parent.kill().expect("end the desktop parent by force");
    parent.wait().expect("reap the desktop parent");
}

fn owner_record_path(home: &TempHome) -> PathBuf {
    home.path.join(state_home::OWNER_RUNTIME_FILE_NAME)
}

fn wait_log_line(path: &Path, needle: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let found = fs::read_to_string(path)
            .map(|text| text.lines().any(|line| line == needle))
            .unwrap_or(false);
        if found {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(LOG_POLL);
    }
}

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("encode event"),
        schema_version: 1,
    }
}

fn convert_change(change: &MessageChange) -> ReadModelChange {
    match change {
        MessageChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => ReadModelChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
            thread_id: thread_id.clone(),
            place: place.map(|value| i64::try_from(value).expect("place")),
        },
        MessageChange::Delete { kind, key } => ReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_events(
    store: &mut Store,
    command_id: &str,
    command_name: &str,
    target_kind: TargetKind,
    target: &str,
    target_stream: &str,
    events: &[Event],
    changes: &[MessageChange],
) {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind,
        target: target.to_string(),
        target_stream: target_stream.to_string(),
        command_name: command_name.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_event).collect(),
        read_model_changes: changes.iter().map(convert_change).collect(),
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit seed");
}

fn apply_events(state: DecisionState, events: &[Event]) -> DecisionState {
    events.iter().fold(state, |next, event| {
        apply(next, event).expect("apply seed event")
    })
}

fn seed_project(store: &mut Store, state: DecisionState, workspace_root: &str) -> DecisionState {
    let project = decide(
        &state,
        &CoreCommand::CreateProject(CreateProject {
            command_id: "cmd-project".to_string(),
            event_id: "evt-project".to_string(),
            stream: format!("project:{PROJECT_ID}"),
            occurred_at: TIME.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: workspace_root.to_string(),
        }),
    )
    .expect("create project");
    commit_events(
        store,
        "cmd-project",
        "project-create",
        TargetKind::Project,
        PROJECT_ID,
        &format!("project:{PROJECT_ID}"),
        &project.events,
        &project.read_model_changes,
    );
    apply_events(state, &project.events)
}

fn seed_provider_record(store: &mut Store, state: DecisionState, identity: &str) -> DecisionState {
    let provider = record_provider_check(
        &state,
        &RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: format!("environment:{identity}"),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        },
    )
    .expect("record provider");
    commit_events(
        store,
        "cmd-provider",
        "provider-record-check",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&provider.event),
        std::slice::from_ref(&provider.read_model_change),
    );
    apply_events(state, std::slice::from_ref(&provider.event))
}

fn seed_agent_settings(
    store: &mut Store,
    state: DecisionState,
    identity: &str,
    settings: LocalAgentSettings,
) -> DecisionState {
    let saved = decide_save_local_agent_settings(
        &state,
        &SaveLocalAgentSettings {
            command_id: "cmd-settings".to_string(),
            event_id: "evt-settings".to_string(),
            stream: format!("environment:{identity}"),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            settings,
        },
    )
    .expect("save settings");
    commit_events(
        store,
        "cmd-settings",
        "local-agent-settings-update",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&saved.event),
        std::slice::from_ref(&saved.read_model_change),
    );
    apply_events(state, std::slice::from_ref(&saved.event))
}

fn seed_thread(store: &mut Store, state: DecisionState) -> DecisionState {
    let thread = decide(
        &state,
        &CoreCommand::CreateThread(CreateThread {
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
    commit_events(
        store,
        "cmd-thread",
        "create-thread",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &thread.events,
        &thread.read_model_changes,
    );
    apply_events(state, &thread.events)
}

fn seed_turn_state(
    home: &TempHome,
    identity: &str,
    workspace_root: &str,
    settings: LocalAgentSettings,
) {
    let path = state_home::database_path(&home.path);
    let mut store = Store::open(&path).expect("open seed store");
    let state = DecisionState::default();
    let state = seed_project(&mut store, state, workspace_root);
    let state = seed_provider_record(&mut store, state, identity);
    let state = seed_agent_settings(&mut store, state, identity, settings);
    seed_thread(&mut store, state);
}

fn turn_agent_settings(request_log: &str) -> LocalAgentSettings {
    let mut arguments = vec!["--turn-script", "wait-cancel"];
    arguments.extend_from_slice(AGENT_MODELS);
    arguments.extend_from_slice(&["--request-log", request_log]);
    agent_settings(&fake_agent_path(), &args(&arguments))
}

fn idle_close_agent_settings(request_log: &str) -> LocalAgentSettings {
    let mut arguments = vec!["--turn-script", "end-turn"];
    arguments.extend_from_slice(AGENT_MODELS);
    arguments.extend_from_slice(&[
        "--close-session",
        "--close-session-delay-ms",
        "30000",
        "--request-log",
        request_log,
    ]);
    agent_settings(&fake_agent_path(), &args(&arguments))
}

#[cfg(windows)]
fn ready_agent_settings(request_log: &str) -> LocalAgentSettings {
    let mut arguments = vec!["--turn-script", "end-turn"];
    arguments.extend_from_slice(AGENT_MODELS);
    arguments.extend_from_slice(&["--request-log", request_log]);
    agent_settings(&fake_agent_path(), &args(&arguments))
}

#[cfg(windows)]
fn read_suspended_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|pid| *pid != 0)
}

#[cfg(windows)]
fn wait_suspended_marker(path: &Path, timeout: Duration) -> u32 {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(pid) = read_suspended_pid(path) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "no suspended agent marker appeared"
        );
        thread::sleep(LOG_POLL);
    }
}

fn assert_second_start_works(home: &TempHome) {
    let port = free_loopback_port("127.0.0.1");
    let mut process = spawn_ready(&home.path, "127.0.0.1", port);
    assert!(process.is_running());
    let _ = process.finish();
}

fn run_status_is(home: &TempHome, status: &str) -> bool {
    let Ok(store) = Store::open(state_home::database_path(&home.path)) else {
        return false;
    };
    let Ok(rows) = store.read_model_rows(RUN_RECORD_KIND) else {
        return false;
    };
    rows.into_iter().any(|row| {
        read_run_record(&row.record_text)
            .is_ok_and(|run| run.thread_id == THREAD_ID && run.status == status)
    })
}

fn wait_run_status(home: &TempHome, status: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if run_status_is(home, status) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(LOG_POLL);
    }
}

fn restart_notice_text(item: &ActivityItemRecord) -> Option<String> {
    match record_field(&item.body, "text") {
        Ok(MessageValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn restart_notice_exists(home: &TempHome) -> bool {
    let Ok(store) = Store::open(state_home::database_path(&home.path)) else {
        return false;
    };
    let Ok(rows) = store.read_model_rows(ACTIVITY_ITEM_RECORD_KIND) else {
        return false;
    };
    rows.into_iter().any(|row| {
        read_activity_item_record(&row.record_text).is_ok_and(|item| {
            item.thread_id == THREAD_ID
                && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                && restart_notice_text(&item).as_deref() == Some(RESTART_NOTICE_TEXT)
        })
    })
}

fn start_session_token(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn send_message_command(port: u16, session: &str, command_id: &str) {
    let response = send_command(
        port,
        session,
        command_id,
        SEND_MESSAGE,
        serde_json::json!({
            "thread_id": THREAD_ID,
            "message_id": MESSAGE_ID,
            "text": "Hello",
            "delivery": "automatic",
        }),
    );
    assert_eq!(response.status, 200, "send message failed");
}

#[test]
fn a31_app_end_stops_ready_server_and_second_start_works() {
    let home = TempHome::new("orphan-ready");
    let (parent, server_pid, _port, _token) = spawn_desktop_parent(&home);
    kill_desktop_parent(parent);
    assert!(
        wait_process_gone(server_pid, STOP_WAIT),
        "server stayed alive after the desktop parent ended"
    );
    assert!(!owner_record_path(&home).exists(), "owner record stayed");
    assert_second_start_works(&home);
}

#[test]
fn a31_app_end_with_agent_in_turn_ends_agent_and_server() {
    let home = TempHome::new("orphan-turn");
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (parent, server_pid) = start_turn_server(&home, &request_log_text);
    wait_for_running_turn(&home, &request_log, &request_log_text);
    kill_desktop_parent(parent);
    assert!(
        wait_process_gone(server_pid, STOP_WAIT),
        "server stayed alive after the desktop parent ended"
    );
    assert!(
        wait_no_processes_with_marker(&request_log_text, STOP_WAIT),
        "the agent process stayed alive"
    );
    assert!(
        run_status_is(&home, THREAD_STATUS_RUNNING),
        "the in-flight run changed during the orderly stop"
    );
    assert!(!owner_record_path(&home).exists(), "owner record stayed");
}

#[test]
fn a31_next_start_cancels_the_in_flight_run_and_adds_its_notice() {
    let home = TempHome::new("orphan-turn-recovery");
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (parent, server_pid) = start_turn_server(&home, &request_log_text);
    wait_for_running_turn(&home, &request_log, &request_log_text);
    kill_desktop_parent(parent);
    assert!(
        wait_process_gone(server_pid, STOP_WAIT),
        "server stayed alive after the desktop parent ended"
    );
    assert!(
        wait_no_processes_with_marker(&request_log_text, STOP_WAIT),
        "the agent process stayed alive"
    );
    assert!(
        run_status_is(&home, THREAD_STATUS_RUNNING),
        "the in-flight run changed during the orderly stop"
    );
    assert!(!owner_record_path(&home).exists(), "owner record stayed");
    let (second_parent, second_pid, _port, _token) = spawn_desktop_parent(&home);
    assert!(
        run_status_is(&home, THREAD_STATUS_CANCELLED),
        "the next start did not cancel the in-flight run"
    );
    assert!(
        restart_notice_exists(&home),
        "the next start did not add the restart notice"
    );
    kill_desktop_parent(second_parent);
    assert!(
        wait_process_gone(second_pid, STOP_WAIT),
        "the second server stayed alive"
    );
    assert!(
        wait_no_processes_with_marker(&request_log_text, STOP_WAIT),
        "an agent from the second start stayed alive"
    );
}

fn start_turn_server(home: &TempHome, request_log_text: &str) -> (Child, u32) {
    let workspace = home.path.join(WORKSPACE_FOLDER);
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let settings = turn_agent_settings(request_log_text);
    let workspace_text = workspace.to_string_lossy().into_owned();
    seed_turn_state(home, &identity, &workspace_text, settings);
    let (parent, server_pid, port, token) = spawn_desktop_parent(home);
    let session = start_session_token(port, &token);
    send_message_command(port, &session, "cmd-send-1");
    (parent, server_pid)
}

fn wait_for_running_turn(home: &TempHome, request_log: &Path, request_log_text: &str) {
    assert!(
        wait_log_line(request_log, "session/prompt", AGENT_WAIT),
        "the agent did not enter a turn"
    );
    assert!(
        wait_run_status(home, THREAD_STATUS_RUNNING, AGENT_WAIT),
        "the run did not start"
    );
    assert!(
        !processes_with_marker(request_log_text).is_empty(),
        "no agent process was running in the turn"
    );
    assert!(
        wait_for_ready_check_end(request_log_text, AGENT_WAIT),
        "the ready check did not end"
    );
}

fn wait_for_ready_check_end(marker: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if processes_with_marker(marker).len() == 1 {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(LOG_POLL);
    }
}

#[test]
fn a31_delayed_close_force_ends_server_and_agent_after_the_limit() {
    let home = TempHome::new("orphan-force");
    let workspace = home.path.join(WORKSPACE_FOLDER);
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let request_log_text = request_log.to_string_lossy().into_owned();
    let settings = idle_close_agent_settings(&request_log_text);
    let workspace_text = workspace.to_string_lossy().into_owned();
    seed_turn_state(&home, &identity, &workspace_text, settings);
    let (parent, server_pid, port, token) = spawn_desktop_parent(&home);
    let session = start_session_token(port, &token);
    send_message_command(port, &session, "cmd-send-1");
    assert!(
        wait_run_status(&home, THREAD_STATUS_COMPLETED, AGENT_WAIT),
        "the agent did not finish its turn"
    );
    assert!(
        !processes_with_marker(&request_log_text).is_empty(),
        "no agent process was running"
    );
    assert!(
        wait_for_ready_check_end(&request_log_text, AGENT_WAIT),
        "the ready check did not end before the forced end"
    );
    kill_desktop_parent(parent);
    assert!(
        wait_process_gone(server_pid, FORCED_STOP_WAIT),
        "server stayed alive past its stop limit"
    );
    assert!(
        wait_no_processes_with_marker(&request_log_text, STOP_WAIT),
        "the agent process stayed alive after the forced end"
    );
    assert!(!owner_record_path(&home).exists(), "owner record stayed");
}

#[test]
fn app_end_before_readiness_exits_with_readiness_write_failed() {
    let home = TempHome::new("orphan-early");
    for attempt in 1..=common::MAX_START_ATTEMPTS {
        let port = free_loopback_port("127.0.0.1");
        let secret = unique_secret("orphan-early-secret");
        let token = derive_token(&secret);
        let line = launch_line(&home.path, "127.0.0.1", port, &secret, &token);
        let log_path = home.path.join(format!("{STDERR_LOG_NAME}-{attempt}"));
        let log_file = File::create(&log_path).expect("create server log");
        let mut child = Command::new(server_binary())
            .current_dir(&home.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(log_file))
            .spawn()
            .expect("spawn server");
        drop(child.stdout.take());
        let mut stdin = child.stdin.take().expect("stdin piped");
        stdin
            .write_all(line.as_bytes())
            .expect("write launch message");
        stdin.flush().expect("flush launch message");
        drop(stdin);
        let Some(status) = wait_child_exit(&mut child, WAIT_TIMEOUT) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server stayed alive after the app ended before readiness");
        };
        let text = fs::read_to_string(&log_path).expect("read server log");
        let logs: Vec<JsonValue> = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if logs
            .iter()
            .any(|log| log["error_tag"].as_str() == Some("listener-bind-failed"))
            && attempt < common::MAX_START_ATTEMPTS
        {
            continue;
        }
        assert_eq!(status.code(), Some(i32::from(EXIT_STARTUP_FAILURE)));
        assert!(
            logs.iter()
                .any(|log| log["error_tag"].as_str() == Some("readiness-write-failed")),
            "server log did not hold readiness-write-failed: {text}"
        );
        assert!(!owner_record_path(&home).exists(), "owner record stayed");
        return;
    }
    unreachable!("bounded start attempts return or panic");
}

#[cfg(windows)]
#[test]
fn b504_server_job_ends_suspended_agent_when_server_is_killed() {
    let home = TempHome::new("sleeping-agent");
    let workspace = home.path.join(WORKSPACE_FOLDER);
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let request_log_text = request_log.to_string_lossy().into_owned();
    let workspace_text = workspace.to_string_lossy().into_owned();
    seed_turn_state(
        &home,
        &identity,
        &workspace_text,
        ready_agent_settings(&request_log_text),
    );
    let release = home.path.join(SUSPENDED_SPAWN_RELEASE_NAME);
    let release_text = release.to_string_lossy().into_owned();
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("sleeping-secret");
    let token = derive_token(&secret);
    let (mut process, _, _line) = spawn_ready_reports_in_folder_with_env(
        &home.path,
        None,
        "127.0.0.1",
        port,
        &secret,
        &token,
        &[(raktar_host::SUSPENDED_SPAWN_WAIT_ENV, release_text.as_str())],
    );
    let marker = release.with_extension(SUSPENDED_SPAWN_MARKER_EXTENSION);
    let agent_pid = wait_suspended_marker(&marker, AGENT_WAIT);
    assert!(
        process_alive(agent_pid),
        "the suspended agent did not start"
    );
    process.hard_kill();
    let _ = process.finish();
    assert!(
        wait_process_gone(agent_pid, STOP_WAIT),
        "the suspended agent stayed after the server ended"
    );
    assert!(
        wait_no_processes_with_marker(&request_log_text, STOP_WAIT),
        "an agent process stayed after the server ended"
    );
}
