mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use common::catalog::{BASE_SECONDS, test_clock};
use common::http::{Response, envelope, request};
use common::rig::Rig;
use raktar_host::FileContentRequest;
use raktar_server::http::{FileContentBackend, FileContentHook, ReadFileFuture};
use raktar_server::workspace_folders::PathResolveError;
use raktar_wire::FILE_CONTENT_READ;
use serde_json::json;
use tokio::sync::oneshot;
use tracing_subscriber::fmt::MakeWriter;

const CONTENT_PATH: &str = "/v1/files/content";
const FILES_SCOPE: &[&str] = &["files-read"];
const SESSION_TOKEN: &str = "task-476-file-hook-session";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 10_000;
const SHORT_READ_TIME_LIMIT: Duration = Duration::from_secs(1);
const WAIT_BOUND: Duration = Duration::from_secs(10);
const UNREACHABLE_HOST: &str = "192.0.2.1";
const STALLED_SENTINEL: &str = "raktar-476-stalled-file-sentinel";
const CONTROL_TEXT: &str = "raktar-476-control-file-text";
#[cfg(unix)]
const UNIX_ROOT_FOLDER: &str = "/";
#[cfg(unix)]
const UNIX_ROOT_NETWORK_PATH: &str = "//server/share/a.md";
#[cfg(unix)]
const UNIX_LOCAL_CONTROL_FILE: &str = "control.txt";
#[cfg(unix)]
const UNIX_LOCAL_CONTROL_SENTINEL: &str = "raktar-742-unix-local-control-body";
#[cfg(unix)]
const UNIX_F1_CONTROL_SENTINEL: &str = "raktar-742-f1-unix-control-body";
#[cfg(unix)]
const UNIX_R2_CONTROL_SENTINEL: &str = "raktar-742-r2-unix-prefix-control-body";
#[cfg(unix)]
const UNIX_F1_EMPTY_FOLDERS: [&str; 3] = [r"\/..", r"\\server\share/..", "//"];
#[cfg(unix)]
const UNIX_F1_MIXED_FOLDER: &str = r"/\/..";
#[cfg(unix)]
const UNIX_R2_PREFIX_DOT: &str = "//.";
#[cfg(unix)]
const UNIX_R2_PREFIX_PARENT: &str = "//..";
#[cfg(unix)]
const UNIX_R2_PREFIX_QUESTION: &str = "//?";
#[cfg(unix)]
const UNIX_R2_PREFIX_OTHER_SHARE: &str = "//other/share/../..";
#[cfg(windows)]
const WIN_SHARE_PROJECT: &str = r"\\server-476\share-476\project";
#[cfg(windows)]
const WIN_SHARE_DRIVE_FOLDER: &str = r"\\server-476\share-476\C:\project";
#[cfg(windows)]
const WIN_SHARE_DRIVE_CASES: [&str; 3] = [
    r"\\server-476\share-476\project\Z:secret-742.txt",
    r"\\server-476\share-476\project\C:secret-742.txt",
    r"\\server-476\share-476\project\C:\Windows\win.ini",
];
#[cfg(windows)]
const WIN_RELATIVE_DRIVE_CASES: [&str; 2] = [r"sub\Z:secret-742.txt", r"sub\C:secret-742.txt"];
#[cfg(windows)]
const WIN_R4_CONTROL_SENTINEL: &str = "raktar-742-r4-win-control-body";
#[cfg(windows)]
const WIN_NT_PREFIX_FILES: [&str; 3] = [
    r"\??\UNC\server\share\secret.txt",
    "/??/UNC/server/share/secret.txt",
    r"\??\C:\proj\a.txt",
];
#[cfg(windows)]
const WIN_NT_PREFIX_FOLDERS: [&str; 4] = [r"\proj", "proj", ".", r"C:\proj"];
#[cfg(windows)]
const WIN_NT_CONTROL_SENTINEL: &str = "raktar-742-nt-prefix-win-control-body";

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_max_level(tracing::Level::DEBUG)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("install log capture subscriber");
    });
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn post_content(port: u16, session: &str, folder: &str, file_path: &str) -> Response {
    let body = envelope(
        "command",
        Some("file-hook-1"),
        FILE_CONTENT_READ,
        json!({"folder": folder, "file_path": file_path}),
    );
    let authorization = format!("Bearer {session}");
    request(
        port,
        "POST",
        CONTENT_PATH,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}

fn assert_refusal(response: &Response, expected_reason: &str, leaked: &[&str]) {
    assert_eq!(response.status, 400);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "error");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["tag"], "invalid-request");
    assert_eq!(payload["details"]["reason"], expected_reason);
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
    let logs = captured_logs();
    for needle in leaked {
        assert!(!raw_body.contains(needle), "reply leaked {needle}");
        assert!(!debug.contains(needle), "debug output leaked {needle}");
        assert!(!logs.contains(needle), "log output leaked {needle}");
    }
}

struct StallingReadBackend {
    entered: Mutex<Option<oneshot::Sender<()>>>,
}

impl StallingReadBackend {
    fn new() -> (Self, oneshot::Receiver<()>) {
        let (entered_tx, entered_rx) = oneshot::channel();
        (
            Self {
                entered: Mutex::new(Some(entered_tx)),
            },
            entered_rx,
        )
    }
}

impl FileContentBackend for StallingReadBackend {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        Ok(path.to_path_buf())
    }

    fn read_file(&self, _request: FileContentRequest) -> Option<ReadFileFuture> {
        let sender = match self.entered.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(tx) = sender {
            let _ = tx.send(());
        }
        Some(Box::pin(std::future::pending()))
    }
}

// Area 16, A20, B58, B59, E6 (recount row 16-A20-03).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a20_03_network_paths_make_zero_file_system_calls() {
    install_log_capture();
    let hook = FileContentHook::counting();
    let counters = hook.counters();
    let rig = Rig::spawn_with_file_content_hook("task-476-16-a20-03", test_clock(), hook)
        .await
        .ready()
        .await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    fs::write(project.join("control.txt"), CONTROL_TEXT).expect("write control file");
    let folder = path_text(&project);
    let leaked = [UNREACHABLE_HOST, "host-476", "share-476", "secret-476.txt"];
    let cases = [
        r"\\host-476\share-476\secret-476.txt".to_string(),
        "//host-476/share-476/secret-476.txt".to_string(),
        format!(r"\\{UNREACHABLE_HOST}\share-476\secret-476.txt"),
        format!("//{UNREACHABLE_HOST}/share-476/secret-476.txt"),
        r"\\?\C:\share-476\secret-476.txt".to_string(),
        r"\\.\pipe\share-476".to_string(),
        r"\\host-476\share-476\project\..\outside\secret-476.txt".to_string(),
    ];
    for file_path in &cases {
        let response = post_content(rig.port, SESSION_TOKEN, &folder, file_path);
        assert_refusal(&response, "path-outside-folder", &leaked);
        assert_eq!(counters.resolve_calls(), 0);
        assert_eq!(counters.read_calls(), 0);
        assert_eq!(counters.identity_calls(), 0);
        assert_eq!(counters.total_calls(), 0);
    }
    #[cfg(unix)]
    assert_unix_double_slash_zero_calls(&rig, &folder, &counters);
    let control = post_content(rig.port, SESSION_TOKEN, &folder, "control.txt");
    assert_eq!(control.status, 200);
    assert_eq!(control.json()["payload"]["contents"], CONTROL_TEXT);
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}

#[cfg(unix)]
fn assert_unix_double_slash_zero_calls(
    rig: &Rig,
    folder: &str,
    counters: &raktar_server::http::FileContentCounters,
) {
    let outside = rig.home.path.join("outside-476");
    fs::create_dir_all(&outside).expect("create outside folder");
    let target = outside.join("unix-secret-476.txt");
    let sentinel = "raktar-476-unix-double-slash-sentinel";
    fs::write(&target, sentinel).expect("write outside file");
    let double_slash = format!("/{}", path_text(&target));
    assert!(double_slash.starts_with("//"));
    let response = post_content(rig.port, SESSION_TOKEN, folder, &double_slash);
    assert_refusal(
        &response,
        "path-outside-folder",
        &[sentinel, "unix-secret-476.txt"],
    );
    assert_eq!(counters.total_calls(), 0);
}

#[cfg(unix)]
fn assert_zero_calls(counters: &raktar_server::http::FileContentCounters) {
    assert_eq!(counters.resolve_calls(), 0);
    assert_eq!(counters.read_calls(), 0);
    assert_eq!(counters.identity_calls(), 0);
    assert_eq!(counters.total_calls(), 0);
}

#[cfg(unix)]
fn assert_unix_local_positive_controls(
    port: u16,
    folder: &str,
    control_path: &str,
    counters: &raktar_server::http::FileContentCounters,
) {
    for file_path in [UNIX_LOCAL_CONTROL_FILE, control_path] {
        counters.reset();
        let response = post_content(port, SESSION_TOKEN, folder, file_path);
        assert_eq!(response.status, 200);
        assert_eq!(
            response.json()["payload"]["contents"],
            UNIX_LOCAL_CONTROL_SENTINEL
        );
        assert!(counters.resolve_calls() > 0);
        assert_eq!(counters.read_calls(), 1);
        assert_eq!(counters.identity_calls(), 1);
    }
}

#[cfg(unix)]
fn assert_unix_double_slash_refused(
    port: u16,
    folder: &str,
    file_path: &str,
    leaked: &[&str],
    counters: &raktar_server::http::FileContentCounters,
) {
    let response = post_content(port, SESSION_TOKEN, folder, file_path);
    assert_refusal(&response, "path-outside-folder", leaked);
    assert_zero_calls(counters);
}

#[cfg(unix)]
async fn spawn_unix_control_rig(
    name: &str,
    sentinel: &str,
) -> (
    Rig,
    raktar_server::http::FileContentCounters,
    String,
    String,
) {
    install_log_capture();
    let hook = FileContentHook::counting();
    let counters = hook.counters();
    let rig = Rig::spawn_with_file_content_hook(name, test_clock(), hook)
        .await
        .ready()
        .await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let control_file = project.join(UNIX_LOCAL_CONTROL_FILE);
    fs::write(&control_file, sentinel).expect("write control file");
    (rig, counters, path_text(&project), path_text(&control_file))
}

// Area 16, A20, B58, B59, E6 (recount row 16-A20-03).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b59_e6_16_a20_03_unix_local_folder_refuses_double_slash_paths() {
    let (rig, counters, folder, control_path) =
        spawn_unix_control_rig("bug-742-16-a20-03", UNIX_LOCAL_CONTROL_SENTINEL).await;
    let same_folder_double_slash = format!("/{control_path}");
    assert!(same_folder_double_slash.starts_with("//"));
    let leaked = [
        UNIX_LOCAL_CONTROL_SENTINEL,
        &same_folder_double_slash,
        &control_path,
    ];

    assert_unix_double_slash_refused(
        rig.port,
        &folder,
        &same_folder_double_slash,
        &leaked,
        &counters,
    );
    assert_unix_double_slash_refused(
        rig.port,
        UNIX_ROOT_FOLDER,
        UNIX_ROOT_NETWORK_PATH,
        &[UNIX_ROOT_NETWORK_PATH, "server/share", "a.md"],
        &counters,
    );
    assert_unix_double_slash_refused(
        rig.port,
        UNIX_ROOT_FOLDER,
        &same_folder_double_slash,
        &leaked,
        &counters,
    );
    assert_unix_local_positive_controls(rig.port, &folder, &control_path, &counters);
    rig.shutdown().await;
}

// Area 16, A20, B58, B59, E6 (recount row 16-A20-03).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b59_e6_16_a20_03_unix_degenerated_folders_make_zero_calls() {
    let (rig, counters, folder, control_path) =
        spawn_unix_control_rig("bug-742-f1-16-a20-03", UNIX_F1_CONTROL_SENTINEL).await;
    let double_slash = format!("/{control_path}");
    let mixed_slash = format!("{UNIX_F1_MIXED_FOLDER}{control_path}");

    for bad_folder in UNIX_F1_EMPTY_FOLDERS {
        assert_unix_double_slash_refused(
            rig.port,
            bad_folder,
            &double_slash,
            &[UNIX_F1_CONTROL_SENTINEL, &double_slash, &control_path],
            &counters,
        );
    }
    assert_unix_double_slash_refused(
        rig.port,
        UNIX_F1_MIXED_FOLDER,
        &mixed_slash,
        &[UNIX_F1_CONTROL_SENTINEL, &mixed_slash, &control_path],
        &counters,
    );
    let control = post_content(rig.port, SESSION_TOKEN, &folder, UNIX_LOCAL_CONTROL_FILE);
    assert_eq!(control.status, 200);
    assert_eq!(
        control.json()["payload"]["contents"],
        UNIX_F1_CONTROL_SENTINEL
    );
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}

#[cfg(unix)]
fn unix_r2_refusal_cases(folder: &str, control_path: &str) -> Vec<(String, String)> {
    let double_folder = format!("/{folder}");
    let triple_folder = format!("//{folder}");
    let double_file = format!("/{control_path}");
    let triple_file = format!("//{control_path}");
    let dot_folder = format!("{UNIX_R2_PREFIX_DOT}{folder}");
    let dot_file = format!("{UNIX_R2_PREFIX_DOT}{control_path}");
    let parent_folder = format!("{UNIX_R2_PREFIX_PARENT}{folder}");
    let parent_file = format!("{UNIX_R2_PREFIX_PARENT}{control_path}");
    let question_folder = format!("{UNIX_R2_PREFIX_QUESTION}{folder}");
    let question_file = format!("{UNIX_R2_PREFIX_QUESTION}{control_path}");
    let other_folder = format!("{UNIX_R2_PREFIX_OTHER_SHARE}{folder}");
    let other_file = format!("{UNIX_R2_PREFIX_OTHER_SHARE}{control_path}");
    let above_share = format!("{double_folder}/../../project/{UNIX_LOCAL_CONTROL_FILE}");
    vec![
        (triple_folder.clone(), double_file.clone()),
        (triple_folder, triple_file.clone()),
        (double_folder.clone(), triple_file),
        (parent_folder.clone(), double_file.clone()),
        (parent_folder, parent_file.clone()),
        (dot_folder.clone(), double_file.clone()),
        (dot_folder, dot_file.clone()),
        (double_folder.clone(), dot_file),
        (double_folder.clone(), parent_file),
        (question_folder, question_file),
        (other_folder, double_file),
        (double_folder.clone(), other_file),
        (double_folder, above_share),
    ]
}

// Area 16, A20, B58, B59, E6 (recount row 16-A20-03).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b59_e6_16_a20_03_unix_triple_slash_and_prefix_escapes_zero_calls() {
    let (rig, counters, folder, control_path) =
        spawn_unix_control_rig("bug-742-r2-16-a20-03", UNIX_R2_CONTROL_SENTINEL).await;
    for (bad_folder, bad_file) in unix_r2_refusal_cases(&folder, &control_path) {
        assert_unix_double_slash_refused(
            rig.port,
            &bad_folder,
            &bad_file,
            &[UNIX_R2_CONTROL_SENTINEL, &bad_file, &control_path],
            &counters,
        );
    }
    let control = post_content(rig.port, SESSION_TOKEN, &folder, UNIX_LOCAL_CONTROL_FILE);
    assert_eq!(control.status, 200);
    assert_eq!(
        control.json()["payload"]["contents"],
        UNIX_R2_CONTROL_SENTINEL
    );
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}

#[cfg(windows)]
async fn spawn_windows_control_rig(
    name: &str,
    sentinel: &str,
) -> (Rig, raktar_server::http::FileContentCounters, String) {
    install_log_capture();
    let hook = FileContentHook::counting();
    let counters = hook.counters();
    let rig = Rig::spawn_with_file_content_hook(name, test_clock(), hook)
        .await
        .ready()
        .await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    fs::write(project.join("control.txt"), sentinel).expect("write control file");
    (rig, counters, path_text(&project))
}

// Area 16, A20, B26, B59, E6 (recount row 16-A20-03).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b26_b59_e6_16_a20_03_windows_drive_prefix_segments_make_zero_calls() {
    let (rig, counters, local_folder) =
        spawn_windows_control_rig("bug-742-r4-f1-16-a20-03", WIN_R4_CONTROL_SENTINEL).await;

    for file_path in WIN_SHARE_DRIVE_CASES {
        let response = post_content(rig.port, SESSION_TOKEN, WIN_SHARE_PROJECT, file_path);
        assert_refusal(
            &response,
            "path-outside-folder",
            &["secret-742.txt", "win.ini"],
        );
        assert_eq!(counters.total_calls(), 0);
    }
    let drive_folder = post_content(
        rig.port,
        SESSION_TOKEN,
        WIN_SHARE_DRIVE_FOLDER,
        r"\other-742-dir\secret-742.txt",
    );
    assert_refusal(
        &drive_folder,
        "path-outside-folder",
        &["other-742-dir", "secret-742.txt"],
    );
    assert_eq!(counters.total_calls(), 0);
    for file_path in WIN_RELATIVE_DRIVE_CASES {
        let response = post_content(rig.port, SESSION_TOKEN, &local_folder, file_path);
        assert_refusal(&response, "path-outside-folder", &["secret-742.txt"]);
        assert_eq!(counters.total_calls(), 0);
    }
    let control = post_content(rig.port, SESSION_TOKEN, &local_folder, "control.txt");
    assert_eq!(control.status, 200);
    assert_eq!(
        control.json()["payload"]["contents"],
        WIN_R4_CONTROL_SENTINEL
    );
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}

// Area 16, A20, B58, B59, E6 (recount row 16-A20-03).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b59_e6_16_a20_03_windows_nt_prefix_and_relative_folders_zero_calls() {
    let (rig, counters, local_folder) =
        spawn_windows_control_rig("bug-742-nt-16-a20-03", WIN_NT_CONTROL_SENTINEL).await;
    let leaked = [
        "secret.txt",
        r"server\share",
        "server/share",
        r"\??\",
        "/??/",
    ];
    for folder in WIN_NT_PREFIX_FOLDERS {
        for file_path in WIN_NT_PREFIX_FILES {
            let response = post_content(rig.port, SESSION_TOKEN, folder, file_path);
            assert_refusal(&response, "path-outside-folder", &leaked);
            assert_eq!(counters.total_calls(), 0);
        }
    }
    let control = post_content(rig.port, SESSION_TOKEN, &local_folder, "control.txt");
    assert_eq!(control.status, 200);
    assert_eq!(
        control.json()["payload"]["contents"],
        WIN_NT_CONTROL_SENTINEL
    );
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}

async fn await_stalled_response(
    entered_rx: oneshot::Receiver<()>,
    mut request_task: tokio::task::JoinHandle<Response>,
) -> (Response, bool) {
    tokio::select! {
        biased;
        entered = tokio::time::timeout(WAIT_BOUND, entered_rx) => {
            entered
                .expect("stalling reader entered within bound")
                .expect("entered channel open");
            let response = tokio::time::timeout(WAIT_BOUND, request_task)
                .await
                .expect("time limit refusal arrived within bound")
                .expect("request task joined");
            (response, true)
        }
        joined = tokio::time::timeout(WAIT_BOUND, &mut request_task) => {
            let response = joined
                .expect("time limit refusal arrived within bound")
                .expect("request task joined");
            (response, false)
        }
    }
}

// Area 16, A5, E1 (recount row 16-A5-06).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a5_06_stalling_file_read_fails_with_time_limit_refusal() {
    install_log_capture();
    let (backend, entered_rx) = StallingReadBackend::new();
    let hook = FileContentHook::counting()
        .with_time_limit(SHORT_READ_TIME_LIMIT)
        .with_backend(Arc::new(backend));
    let counters = hook.counters();
    let rig = Rig::spawn_with_file_content_hook("task-476-16-a5-06", test_clock(), hook)
        .await
        .ready()
        .await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    fs::write(project.join("stalled.txt"), STALLED_SENTINEL).expect("write stalled file");
    let folder = path_text(&project);
    let port = rig.port;
    let request_task = tokio::task::spawn_blocking(move || {
        post_content(port, SESSION_TOKEN, &folder, "stalled.txt")
    });
    let (response, entered) = await_stalled_response(entered_rx, request_task).await;
    assert_refusal(&response, "file-access-failed", &[STALLED_SENTINEL]);
    if entered {
        assert_eq!(counters.read_calls(), 1);
    } else {
        assert!(counters.read_calls() <= 1);
    }
    assert_eq!(counters.identity_calls(), 0);
    rig.shutdown().await;
}
