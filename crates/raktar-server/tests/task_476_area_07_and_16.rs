mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::catalog::{BASE_SECONDS, test_clock};
use common::http::{Response, envelope, issue_pass, request, send_command, start_session};
use common::rig::{HOST, Rig, token_for_seconds};
use common::ws::{Handshake, WsRead, connect};
use common::{
    ServerProcess, TempHome, assert_ready_line, derive_token, free_loopback_port,
    spawn_ready_reports_in_folder_with_env, unique_secret,
};
use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
    WORKSPACE_ROOT_MAX_CHARS, utf16_length,
};
use raktar_wire::{EnvelopeKind, FILE_CONTENT_READ, FILE_DIFF_READ, PROJECT_CREATE};
use serde_json::{Value, json};

const DIFF_PATH: &str = "/v1/files/diff";
const CONTENT_PATH: &str = "/v1/files/content";
const FILES_SCOPE: &[&str] = &["files-read"];
const SESSION_TOKEN: &str = "task-476-files-session";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 10_000;
const MAX_FILE_PATH_CHARS: usize = 4096;
const FOLDER_PADDING_EXTRA: usize = 200;
const MANY_PROJECT_COUNT: usize = 35;
const SOCKET_READ_TIMEOUT: Duration = Duration::from_secs(15);
const UNREACHABLE_HOST: &str = "192.0.2.1";
const MESSAGE_FIELD: &str = "message";
const TAG_FIELD: &str = "tag";

struct RealServer {
    process: ServerProcess,
    _home: TempHome,
    port: u16,
    session: String,
}

impl RealServer {
    fn start(label: &str, folder: Option<&Path>, env: &[(&str, &str)]) -> Self {
        let home = TempHome::new(label);
        let port = free_loopback_port(HOST);
        let secret = unique_secret("task-476-secret");
        let token = derive_token(&secret);
        let (process, _, line) = spawn_ready_reports_in_folder_with_env(
            &home.path, folder, HOST, port, &secret, &token, env,
        );
        assert_ready_line(&line);
        let port = process.port();
        let started = start_session(port, &token);
        assert_eq!(started.status, 200);
        let session = started.json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();
        Self {
            process,
            _home: home,
            port,
            session,
        }
    }

    fn finish_stderr(self) -> Vec<String> {
        self.process.finish().stderr
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn drive_root_for(path: &Path) -> PathBuf {
    if cfg!(windows) {
        let canonical = fs::canonicalize(path).expect("canonicalize path");
        let root = canonical.ancestors().last().expect("drive root");
        let text = root.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
        return root.to_path_buf();
    }
    PathBuf::from("/")
}

fn post_route(port: u16, session: &str, path: &str, name: &str, payload: Value) -> Response {
    let body = envelope("command", Some("req-1"), name, payload);
    let authorization = format!("Bearer {session}");
    request(
        port,
        "POST",
        path,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}

fn assert_diff_not_allowed(response: &Response, leaked: &[&str]) {
    assert_eq!(response.status, 400);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "error");
    assert_eq!(body["name"], FILE_DIFF_READ);
    let payload = &body["payload"];
    assert_eq!(payload["tag"], "invalid-request");
    assert_eq!(payload["details"]["reason"], "folder-not-allowed");
    for field in ["file_change", "patch", "is_truncated"] {
        assert!(payload.get(field).is_none(), "error carries {field}");
    }
    assert_no_leak(response, leaked);
}

fn assert_content_outside_folder(response: &Response, leaked: &[&str]) {
    assert_eq!(response.status, 400);
    let body = response.json();
    assert_eq!(body["kind"], "error");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["tag"], "invalid-request");
    assert_eq!(payload["details"]["reason"], "path-outside-folder");
    assert!(payload["details"].get("resolved_path").is_none());
    for field in [
        "file_path",
        "contents",
        "size_in_bytes",
        "is_truncated",
        "is_read_only",
    ] {
        assert!(payload.get(field).is_none(), "error carries {field}");
    }
    assert_no_leak(response, leaked);
}

fn assert_no_leak(response: &Response, leaked: &[&str]) {
    let raw_body = String::from_utf8_lossy(&response.body);
    let debug = format!("{response:?}");
    for needle in leaked {
        assert!(!raw_body.contains(needle), "reply leaked {needle}");
        assert!(!debug.contains(needle), "debug output leaked {needle}");
    }
}

fn assert_logs_clean(lines: &[String], leaked: &[&str]) {
    for line in lines {
        for needle in leaked {
            assert!(!line.contains(needle), "server log leaked {needle}");
        }
    }
}

fn project_payload(project_id: &str, title: &str, root: &str) -> Value {
    json!({
        "project_id": project_id,
        "title": title,
        "workspace_root": root,
        "create_folder": false,
    })
}

fn pad_existing_folder_over_limit(folder: &Path, target_len: usize) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    let mut text = path_text(folder);
    while utf16_length(&text) < target_len {
        text.push(separator);
        text.push('.');
    }
    assert!(utf16_length(&text) > MAX_FILE_PATH_CHARS);
    text
}

fn pad_tilde_path_to_utf16_len(target_len: usize) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    let mut text = format!("~{separator}work");
    let mut remaining = target_len
        .checked_sub(utf16_length(&text))
        .expect("target length covers tilde prefix");
    if remaining % 2 == 1 {
        text.push(separator);
        text.push('x');
        text.push(separator);
        text.push_str("..");
        remaining -= 5;
    }
    while remaining >= 2 {
        text.push(separator);
        text.push('.');
        remaining -= 2;
    }
    assert_eq!(remaining, 0);
    assert_eq!(utf16_length(&text), target_len);
    text
}

async fn start_files_rig(name: &str) -> (Rig, String) {
    let rig = Rig::spawn(name, test_clock()).await.ready().await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    (rig, SESSION_TOKEN.to_string())
}

// 07-A13-03 (spec 07 A13, B14, B15, B29, E12).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_07_a13_03_file_diff_at_drive_root_and_child_fails_folder_not_allowed() {
    let start_dir = TempHome::new("task-476-a13-03-start");
    let inside = TempHome::new("task-476-a13-03-inside");
    let sentinel = "raktar-476-sentinel-body";
    fs::write(inside.path.join("raktar-476-sentinel.txt"), sentinel).expect("write sentinel");
    let root = drive_root_for(&start_dir.path);
    assert!(inside.path.starts_with(&root));
    let server = RealServer::start("task-476-a13-03", Some(&start_dir.path), &[]);
    let create = send_command(
        server.port,
        &server.session,
        "cmd-root-project",
        PROJECT_CREATE,
        project_payload("project-root", "Root", &path_text(&root)),
    );
    assert_eq!(create.status, 200);
    let leaked = ["diff --git", sentinel, "file_change", "patch"];
    for target in [&root, &inside.path] {
        let response = post_route(
            server.port,
            &server.session,
            DIFF_PATH,
            FILE_DIFF_READ,
            json!({
                "folder": path_text(target),
                "file_path": "raktar-476-sentinel.txt",
            }),
        );
        assert_diff_not_allowed(&response, &leaked);
    }
    let stderr = server.finish_stderr();
    assert_logs_clean(&stderr, &leaked);
}

// 16-A20-03 (spec 16 A20, B58, B59, E6).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a20_03_network_path_outside_folder_refuses_cleanly() {
    let project = TempHome::new("task-476-a20-03-project");
    let folder = path_text(&project.path);
    let server = RealServer::start("task-476-a20-03", None, &[]);
    let leaked = [UNREACHABLE_HOST, "secret.txt", "share"];
    let cases = [
        format!(r"\\{UNREACHABLE_HOST}\share\secret.txt"),
        format!("//{UNREACHABLE_HOST}/share/secret.txt"),
        format!(r"\\{UNREACHABLE_HOST}\share\project\..\outside\secret.txt"),
    ];
    for file_path in &cases {
        let response = post_route(
            server.port,
            &server.session,
            CONTENT_PATH,
            FILE_CONTENT_READ,
            json!({"folder": folder, "file_path": file_path}),
        );
        assert_content_outside_folder(&response, &leaked);
    }
    #[cfg(unix)]
    assert_unix_leading_double_slash_refuses(&server, &folder);
    let stderr = server.finish_stderr();
    assert_logs_clean(&stderr, &leaked);
}

#[cfg(unix)]
fn assert_unix_leading_double_slash_refuses(server: &RealServer, folder: &str) {
    let outside = TempHome::new("task-476-a20-03-unix-outside");
    let existing = outside.path.join("real-secret.txt");
    let sentinel = "unix-double-slash-secret-body";
    fs::write(&existing, sentinel).expect("write existing file");
    let double_slash = format!("/{}", path_text(&existing));
    assert!(double_slash.starts_with("//"));
    let response = post_route(
        server.port,
        &server.session,
        CONTENT_PATH,
        FILE_CONTENT_READ,
        json!({"folder": folder, "file_path": double_slash}),
    );
    assert_content_outside_folder(&response, &[sentinel, "real-secret.txt"]);
}

// 16-A20-07 (spec 16 A20, B58, B59, E6).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a20_07_home_marker_uses_network_home_and_refuses() {
    let project = TempHome::new("task-476-a20-07-project");
    let folder = path_text(&project.path);
    let network_home = if cfg!(windows) {
        format!(r"\\{UNREACHABLE_HOST}\net-home")
    } else {
        format!("//{UNREACHABLE_HOST}/net-home")
    };
    let env_name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let server = RealServer::start("task-476-a20-07", None, &[(env_name, &network_home)]);
    let leaked = [UNREACHABLE_HOST, "net-home", "secret.txt"];
    let cases: &[&str] = if cfg!(windows) {
        &["~/secret.txt", r"~\secret.txt", "~"]
    } else {
        &["~/secret.txt", "~"]
    };
    for file_path in cases {
        let response = post_route(
            server.port,
            &server.session,
            CONTENT_PATH,
            FILE_CONTENT_READ,
            json!({"folder": folder, "file_path": file_path}),
        );
        assert_content_outside_folder(&response, &leaked);
    }
    let stderr = server.finish_stderr();
    assert_logs_clean(&stderr, &leaked);
}

// 16-A6-16 and 16-A26-03 (spec 16 A6, A26).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a6_16_a26_03_folder_path_over_4096_chars_succeeds() {
    let (rig, session) = start_files_rig("task-476-folder-len").await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let expected = "long folder text";
    fs::write(project.join("note.txt"), expected).expect("write note file");
    let long_folder =
        pad_existing_folder_over_limit(&project, MAX_FILE_PATH_CHARS + FOLDER_PADDING_EXTRA);
    let response = post_route(
        rig.port,
        &session,
        CONTENT_PATH,
        FILE_CONTENT_READ,
        json!({"folder": long_folder, "file_path": "note.txt"}),
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(body["kind"], "reply");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["file_path"], "note.txt");
    assert_eq!(payload["contents"], expected);
    assert_eq!(
        payload["size_in_bytes"].as_u64(),
        Some(expected.len() as u64)
    );
    assert_eq!(payload["is_truncated"], false);
    rig.shutdown().await;
}

// 16-A26-05 (spec 16 A26).
#[cfg(windows)]
fn find_other_drive_root(path: &Path) -> Option<PathBuf> {
    let current_text = path_text(path);
    let current_drive = current_text.chars().next()?.to_ascii_uppercase();
    for letter in b'C'..=b'Z' {
        let candidate = char::from(letter);
        if candidate == current_drive {
            continue;
        }
        let root = PathBuf::from(format!("{candidate}:\\"));
        if root.is_dir() {
            return Some(root);
        }
    }
    None
}

// 16-A26-05 (spec 16 A26).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a26_05_driveless_path_uses_folder_drive_from_other_cwd_drive() {
    let project = TempHome::new("task-476-a26-05-project");
    let Some(other_drive) = find_other_drive_root(&project.path) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "expected a second drive root on Windows CI for 16-A26-05"
        );
        eprintln!("skipping 16-A26-05 check: no second drive root exists");
        return;
    };
    let sub = project.path.join("sub");
    fs::create_dir_all(&sub).expect("create sub folder");
    let file = sub.join("a.txt");
    let expected = "folder drive text";
    fs::write(&file, expected).expect("write target file");
    let full = path_text(&file);
    let (_, driveless) = full.split_once(':').expect("drive prefix");
    let server = RealServer::start("task-476-a26-05", Some(&other_drive), &[]);
    let response = post_route(
        server.port,
        &server.session,
        CONTENT_PATH,
        FILE_CONTENT_READ,
        json!({"folder": path_text(&project.path), "file_path": driveless}),
    );
    assert_eq!(response.status, 200);
    let payload = response.json()["payload"].clone();
    assert_eq!(payload["file_path"], driveless);
    assert_eq!(payload["contents"], expected);
    assert_eq!(
        payload["size_in_bytes"].as_u64(),
        Some(expected.len() as u64)
    );
    assert_eq!(payload["is_truncated"], false);
    let _ = server.finish_stderr();
}

async fn setup_turn_file_workspace(
    rig: &provider_worker_support::WorkerRig,
    request_log: &str,
    run_counter: &str,
) -> (String, String) {
    let binary = fake_agent_path();
    save_agent(
        rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--request-log",
                request_log,
                "--run-counter",
                run_counter,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(rig, "project-1", "thread-1").await;
    let handle = rig.system.handle();
    let first_run = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(rig, "thread-1", &first_run, THREAD_STATUS_COMPLETED).await;
    let snapshot = rig.workers.snapshot();
    let folder = path_text(&rig.workspace);
    assert_eq!(snapshot.workers[0].folder, folder);
    (snapshot.workers[0].id.clone(), folder)
}

fn assert_invalid_folder_failure(
    projection: &raktar_server::thread_parts::ThreadProjection,
    run_id: &str,
    folder: &str,
) {
    let run = projection
        .runs
        .iter()
        .find(|item| item.run_id == run_id)
        .expect("second run");
    let attempt = projection
        .attempts
        .iter()
        .find(|item| item.attempt_id == run.current_attempt.as_deref().unwrap_or_default())
        .expect("second attempt");
    assert_eq!(attempt.status, THREAD_STATUS_FAILED);
    assert_eq!(projection.thread.status, THREAD_STATUS_FAILED);
    let error = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
        })
        .expect("workspace error item");
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some("invalid-folder")
    );
    assert!(
        turn_support::body_text(error, MESSAGE_FIELD)
            .expect("error message")
            .contains(folder)
    );
}

// 07-A7-02 (spec 07 A7).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_07_a7_02_turn_with_regular_file_as_workspace_root_fails() {
    let rig = start_rig("task-476-a7-02-file-root", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-file-root.txt");
    let run_counter = turn_support::log_path(&rig.home, "runs-file-root.txt");
    let (worker_id, folder) = setup_turn_file_workspace(&rig, &request_log, &run_counter).await;
    assert_eq!(turn_support::counter_lines(&run_counter), 1);
    assert!(rig.workers.close_worker(&worker_id).await);
    fs::remove_dir_all(&rig.workspace).expect("remove workspace folder");
    let file_text = "not a directory";
    fs::write(&rig.workspace, file_text).expect("write file at workspace path");
    assert!(rig.workspace.is_file());
    let handle = rig.system.handle();
    let second_run = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        "thread-1",
        "message-2",
        "Second turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &second_run, THREAD_STATUS_FAILED).await;
    assert_invalid_folder_failure(&projection, &second_run, &folder);
    assert_eq!(turn_support::counter_lines(&run_counter), 1);
    assert_eq!(
        fs::read_to_string(&rig.workspace).expect("read file"),
        file_text
    );
    stop_rig(rig).await;
}

fn create_many_projects(rig: &Rig, session: &str, count: usize) -> Vec<String> {
    let mut ids = Vec::with_capacity(count);
    for index in 0..count {
        let project_id = format!("project-{index:02}");
        let command_id = format!("cmd-project-{index:02}");
        let title = format!("Project {index:02}");
        let folder = rig.home.path.join(&project_id);
        fs::create_dir_all(&folder).expect("create project folder");
        let response = send_command(
            rig.port,
            session,
            &command_id,
            PROJECT_CREATE,
            project_payload(&project_id, &title, &path_text(&folder)),
        );
        assert_eq!(response.status, 200);
        let body = response.json();
        assert_eq!(body["kind"], "reply");
        assert_eq!(body["name"], PROJECT_CREATE);
        assert_eq!(body["payload"]["project"]["project_id"], project_id);
        ids.push(project_id);
    }
    ids
}

fn read_catalog_project_ids(port: u16, session: &str) -> Vec<String> {
    let pass_response = issue_pass(port, session);
    assert_eq!(pass_response.status, 200);
    let pass = pass_response.json()["payload"]["pass"]
        .as_str()
        .expect("connection pass")
        .to_string();
    let mut client = match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    };
    client.send_envelope(EnvelopeKind::Subscribe, Some("cat-1"), "catalog", json!({}));
    let snapshot = match client.recv(SOCKET_READ_TIMEOUT) {
        WsRead::Frame(frame) => frame,
        WsRead::Closed => panic!("socket closed before catalog snapshot"),
        WsRead::Timeout => panic!("timed out waiting for catalog snapshot"),
    };
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    snapshot.payload["projects"]
        .as_array()
        .expect("projects array")
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_string))
        .collect()
}

// 07-A14-01 (spec 07 A14).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_07_a14_01_server_accepts_many_projects_without_count_limit() {
    let rig = Rig::spawn("task-476-a14-01", test_clock())
        .await
        .ready()
        .await;
    let started = start_session(rig.port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(started.status, 200);
    let session = started.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let expected_ids = create_many_projects(&rig, &session, MANY_PROJECT_COUNT);
    let actual_ids = read_catalog_project_ids(rig.port, &session);
    assert_eq!(actual_ids.len(), MANY_PROJECT_COUNT);
    for id in &expected_ids {
        assert!(actual_ids.contains(id), "missing project {id}");
    }
    rig.shutdown().await;
}

// 07-A16-03 (spec 07 A16).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_07_a16_03_workspace_root_length_checked_before_home_expansion() {
    let root = TempHome::new("task-476-a16-03-home");
    let person_home = root.path.join("home-0123456789abcdef0123456789abcdef0123");
    let work = person_home.join("work");
    fs::create_dir_all(&work).expect("create work folder");
    let home_text = path_text(&person_home);
    let server = RealServer::start(
        "task-476-a16-03",
        None,
        &[("HOME", &home_text), ("USERPROFILE", &home_text)],
    );
    let at_limit = pad_tilde_path_to_utf16_len(WORKSPACE_ROOT_MAX_CHARS);
    let expanded_raw = format!("{}{}", home_text, &at_limit[1..]);
    assert!(utf16_length(&expanded_raw) > WORKSPACE_ROOT_MAX_CHARS);
    let accepted = send_command(
        server.port,
        &server.session,
        "cmd-tilde-ok",
        PROJECT_CREATE,
        project_payload("project-tilde-ok", "Tilde Ok", &at_limit),
    );
    assert_eq!(accepted.status, 200);
    let body = accepted.json();
    assert_eq!(body["kind"], "reply");
    assert_eq!(
        body["payload"]["project"]["workspace_root"],
        path_text(&work)
    );
    let over_limit = pad_tilde_path_to_utf16_len(WORKSPACE_ROOT_MAX_CHARS + 1);
    let rejected = send_command(
        server.port,
        &server.session,
        "cmd-tilde-over",
        PROJECT_CREATE,
        project_payload("project-tilde-over", "Tilde Over", &over_limit),
    );
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.json()["payload"]["tag"], "invalid-request");
    let _ = server.finish_stderr();
}
