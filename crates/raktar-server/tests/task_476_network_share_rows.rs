mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use common::catalog::{BASE_SECONDS, test_clock};
use common::http::{Response, envelope, request};
use common::rig::Rig;
#[cfg(windows)]
use raktar_host::HostErrorTag;
use raktar_host::{FileContent, FileContentRequest, FileIdentity};
use raktar_server::http::{FileContentBackend, FileContentHook, ReadFileFuture};
use raktar_server::workspace_folders::{PathResolveError, resolve_path_links};
use raktar_wire::FILE_CONTENT_READ;
use serde_json::{Value, json};
use tracing_subscriber::fmt::MakeWriter;

const CONTENT_PATH: &str = "/v1/files/content";
const FILES_SCOPE: &[&str] = &["files-read"];
const SESSION_TOKEN: &str = "task-476-network-share-session";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 10_000;
const RELATIVE_LINK_NAME: &str = "share-link.txt";
const RELATIVE_LINK_SECRET: &str = "raktar-476-network-link-secret-body";
const RELATIVE_LINK_DEVICE: u64 = 1;
const RELATIVE_LINK_FILE_ID: u64 = 1;
const ERROR_DATA_FIELDS: [&str; 5] = [
    "file_path",
    "contents",
    "size_in_bytes",
    "is_truncated",
    "is_read_only",
];

#[cfg(windows)]
const NETWORK_LINK_TARGET: &str = r"\\?\UNC\server-476\share-476\link-target-476.txt";
#[cfg(not(windows))]
const NETWORK_LINK_TARGET: &str = "//server-476/share-476/link-target-476.txt";

#[cfg(windows)]
const EXPECTED_RESOLVED_LINK: &str = r"\\server-476\share-476\link-target-476.txt";
#[cfg(not(windows))]
const EXPECTED_RESOLVED_LINK: &str = "//server-476/share-476/link-target-476.txt";

#[cfg(windows)]
const CONTENT_LIMIT_BYTES: usize = 1024 * 1024;
#[cfg(windows)]
const LARGE_FILE_EXTRA_BYTES: usize = 64;
#[cfg(windows)]
const LARGE_FILE_SIZE_BYTES: usize = CONTENT_LIMIT_BYTES + LARGE_FILE_EXTRA_BYTES;
#[cfg(windows)]
const LARGE_FILE_BYTE: u8 = b'x';
#[cfg(windows)]
const SHARE_PREFIX: &str = r"\\server-476\share-476\";
#[cfg(windows)]
const SHARE_PROJECT_FOLDER: &str = r"\\server-476\share-476\project";
#[cfg(windows)]
const SHARE_NOTE_RELATIVE: &str = "notes/a.md";
#[cfg(windows)]
const SHARE_NOTE_FULL: &str = r"\\SERVER-476\SHARE-476\PROJECT\sub\..\notes\a.md";
#[cfg(windows)]
const SHARE_NOTE_FORWARD_SLASH: &str = "//server-476/share-476/project/notes/a.md";
#[cfg(windows)]
const SHARE_NOTE_CANONICAL: &str = r"\\?\unc\server-476\share-476\project\notes\a.md";
#[cfg(windows)]
const SHARE_NOTE_TEXT: &str = "share relative text";
#[cfg(windows)]
const SHARE_LARGE_RELATIVE: &str = "notes/large.txt";
#[cfg(windows)]
const SHARE_LARGE_CANONICAL: &str = r"\\?\unc\server-476\share-476\project\notes\large.txt";
#[cfg(windows)]
const SHARE_ESCAPE_FULL: &str =
    r"\\server-476\share-476\project\..\escape-476-dir\escape-secret-476.txt";
#[cfg(windows)]
const SHARE_ROOTED_INSIDE: &str = r"\project\notes\a.md";
#[cfg(windows)]
const SHARE_ROOTED_OUTSIDE_CASES: [&str; 3] = [
    r"\other-742-dir\secret-742.txt",
    "/other-742-dir/secret-742.txt",
    r"\project\..\other-742-dir\secret-742.txt",
];
#[cfg(windows)]
const DEGENERATED_WINDOWS_CASES: [(&str, &str); 3] = [
    (r"\\", "///Windows/win.ini"),
    ("//", "///Windows/win.ini"),
    (r"\\..", r"\\\Windows\win.ini"),
];
#[cfg(windows)]
const VERBATIM_UNC_FOLDER: &str = r"\\?\UNC\server-476\share-476\project";
#[cfg(windows)]
const VERBATIM_UNC_ESCAPE_CASES: [&str; 2] = [
    r"\\?\UNC\server-476\share-476\project\..\other-742-dir\secret-742.txt",
    r"\project\..\other-742-dir\secret-742.txt",
];
#[cfg(windows)]
const SHARE_PROJECT_CANONICAL: &str = r"\\?\UNC\server-476\share-476\project";
#[cfg(windows)]
const SHARE_NON_CANONICAL_VERBATIM: &str = r"\\?\UNC\server-476\share-476\outside\..\project\a.md";
#[cfg(windows)]
const SHARE_DEVICE_ID: u64 = 7;
#[cfg(windows)]
const SHARE_NOTE_FILE_ID: u64 = 101;
#[cfg(windows)]
const SHARE_LARGE_FILE_ID: u64 = 102;
#[cfg(windows)]
const MAPPED_DRIVE_PATH: &str = r"Z:\notes\mapped.md";
#[cfg(windows)]
const MAPPED_TARGET_CANONICAL: &str = r"\\?\UNC\server-476\share-476\notes\mapped.md";
#[cfg(windows)]
const MAPPED_TEXT: &str = "mapped drive text";
#[cfg(windows)]
const MAPPED_DEVICE_ID: u64 = 9;
#[cfg(windows)]
const MAPPED_FILE_ID: u64 = 42;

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

async fn spawn_rig(name: &str, hook: FileContentHook) -> Rig {
    let rig = Rig::spawn_with_file_content_hook(name, test_clock(), hook)
        .await
        .ready()
        .await;
    rig.state
        .install_test_session(SESSION_TOKEN, FILES_SCOPE, SESSION_EXPIRY)
        .await;
    rig
}

fn post_content(port: u16, session: &str, folder: &str, file_path: &str) -> Response {
    let body = envelope(
        "command",
        Some("network-share-1"),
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

fn assert_error_payload(response: &Response, expected_reason: &str, leaked: &[&str]) -> Value {
    assert_eq!(response.status, 400);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "error");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["tag"], "invalid-request");
    assert_eq!(payload["details"]["reason"], expected_reason);
    for field in ERROR_DATA_FIELDS {
        assert!(payload.get(field).is_none(), "error carries {field}");
    }
    assert_no_leak(response, leaked);
    payload.clone()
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

struct RelativeNetworkLinkBackend {
    target: Arc<OnceLock<PathBuf>>,
}

impl FileContentBackend for RelativeNetworkLinkBackend {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        if self.target.get().is_some_and(|target| target == path) {
            return Ok(PathBuf::from(NETWORK_LINK_TARGET));
        }
        resolve_path_links(path)
    }

    fn read_file(&self, _request: FileContentRequest) -> Option<ReadFileFuture> {
        let content = FileContent {
            size_in_bytes: RELATIVE_LINK_SECRET.len() as u64,
            identity: FileIdentity {
                device: RELATIVE_LINK_DEVICE,
                file_id: RELATIVE_LINK_FILE_ID,
            },
            bytes: RELATIVE_LINK_SECRET.as_bytes().to_vec(),
        };
        Some(Box::pin(async move { Ok(content) }))
    }
}

// Area 16, A21, A25, B60, E7 (recount rows 16-A21-02, 16-A25-02).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a21_02_a25_02_relative_link_to_network_path_fails_with_resolved_path() {
    install_log_capture();
    let target = Arc::new(OnceLock::new());
    let hook = FileContentHook::counting().with_backend(Arc::new(RelativeNetworkLinkBackend {
        target: Arc::clone(&target),
    }));
    let counters = hook.counters();
    let rig = spawn_rig("task-476-16-a21-02", hook).await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    target
        .set(project.join(RELATIVE_LINK_NAME))
        .expect("set relative link target");
    let response = post_content(
        rig.port,
        SESSION_TOKEN,
        &path_text(&project),
        RELATIVE_LINK_NAME,
    );
    let payload = assert_error_payload(
        &response,
        "path-resolves-outside-folder",
        &[RELATIVE_LINK_SECRET],
    );
    assert_eq!(payload["details"]["resolved_path"], EXPECTED_RESOLVED_LINK);
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 0);
    assert_eq!(counters.identity_calls(), 0);
    rig.shutdown().await;
}

struct ScriptedLinkBackend {
    target: PathBuf,
    resolved: PathBuf,
    folder_override: Option<(PathBuf, PathBuf)>,
}

impl FileContentBackend for ScriptedLinkBackend {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        #[cfg(windows)]
        let matched = windows_key(path) == windows_key(&self.target);
        #[cfg(not(windows))]
        let matched = path == self.target;
        if matched {
            return Ok(self.resolved.clone());
        }
        if let Some((folder_from, folder_to)) = &self.folder_override {
            #[cfg(windows)]
            let folder_matched = windows_key(path) == windows_key(folder_from);
            #[cfg(not(windows))]
            let folder_matched = path == folder_from;
            if folder_matched {
                return Ok(folder_to.clone());
            }
        }
        resolve_path_links(path)
    }

    fn read_file(&self, _request: FileContentRequest) -> Option<ReadFileFuture> {
        let content = FileContent {
            size_in_bytes: RELATIVE_LINK_SECRET.len() as u64,
            identity: FileIdentity {
                device: RELATIVE_LINK_DEVICE,
                file_id: RELATIVE_LINK_FILE_ID,
            },
            bytes: RELATIVE_LINK_SECRET.as_bytes().to_vec(),
        };
        Some(Box::pin(async move { Ok(content) }))
    }
}

#[cfg(unix)]
fn unix_invalid_link_cases(project_text: &str) -> Vec<(String, String, String)> {
    let double_mid = project_text
        .strip_prefix('/')
        .and_then(|rest| rest.split_once('/'))
        .map(|(head, tail)| format!("//{head}//{tail}/a.md"))
        .expect("unix absolute project path");
    vec![
        (
            project_text.to_string(),
            format!("//.{project_text}/a.md"),
            format!("//.{project_text}/a.md"),
        ),
        (project_text.to_string(), double_mid.clone(), double_mid),
        (
            "/".to_string(),
            "//server".to_string(),
            "//server".to_string(),
        ),
        (
            "/".to_string(),
            "//?/UNC/server/share/a.md".to_string(),
            r"\\server/share/a.md".to_string(),
        ),
    ]
}

async fn assert_scripted_link_e7_refusal(
    name: &str,
    folder: &str,
    resolved: PathBuf,
    folder_override: Option<(PathBuf, PathBuf)>,
    expected_display: Option<&str>,
) {
    let backend = ScriptedLinkBackend {
        target: PathBuf::from(folder).join(RELATIVE_LINK_NAME),
        resolved,
        folder_override,
    };
    let hook = FileContentHook::counting().with_backend(Arc::new(backend));
    let counters = hook.counters();
    let rig = spawn_rig(name, hook).await;
    let response = post_content(rig.port, SESSION_TOKEN, folder, RELATIVE_LINK_NAME);
    let payload = assert_error_payload(
        &response,
        "path-resolves-outside-folder",
        &[RELATIVE_LINK_SECRET],
    );
    if let Some(expected) = expected_display {
        assert_eq!(payload["details"]["resolved_path"], expected);
    }
    assert!(counters.resolve_calls() > 0);
    assert_eq!(counters.read_calls(), 0);
    assert_eq!(counters.identity_calls(), 0);
    rig.shutdown().await;
}

// Area 16, A20, A21, A25, B58, B60, E7 (recount row 16-A20-03).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b60_e7_16_a20_03_unix_relative_link_to_invalid_double_slash_fails() {
    install_log_capture();
    let probe_rig = spawn_rig("bug-742-r3-probe", FileContentHook::counting()).await;
    let project = probe_rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let cases = unix_invalid_link_cases(&path_text(&project));
    for (index, (folder, resolved_text, expected_display)) in cases.into_iter().enumerate() {
        assert_scripted_link_e7_refusal(
            &format!("bug-742-r3-f1-{index}"),
            &folder,
            PathBuf::from(resolved_text),
            None,
            Some(&expected_display),
        )
        .await;
    }
    probe_rig.shutdown().await;
}

#[cfg(windows)]
fn windows_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

#[cfg(windows)]
fn share_file_content(request: &FileContentRequest) -> Result<FileContent, HostErrorTag> {
    let key = windows_key(Path::new(&request.path));
    if key == SHARE_NOTE_CANONICAL {
        return Ok(FileContent {
            size_in_bytes: SHARE_NOTE_TEXT.len() as u64,
            identity: FileIdentity {
                device: SHARE_DEVICE_ID,
                file_id: SHARE_NOTE_FILE_ID,
            },
            bytes: SHARE_NOTE_TEXT.as_bytes().to_vec(),
        });
    }
    if key == SHARE_LARGE_CANONICAL {
        let count = LARGE_FILE_SIZE_BYTES.min(request.max_bytes as usize);
        return Ok(FileContent {
            size_in_bytes: LARGE_FILE_SIZE_BYTES as u64,
            identity: FileIdentity {
                device: SHARE_DEVICE_ID,
                file_id: SHARE_LARGE_FILE_ID,
            },
            bytes: vec![LARGE_FILE_BYTE; count],
        });
    }
    Err(HostErrorTag::FileReadFailed)
}

#[cfg(windows)]
struct WindowsShareBackend;

#[cfg(windows)]
impl FileContentBackend for WindowsShareBackend {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        let key = windows_key(path);
        if key.starts_with(SHARE_PREFIX)
            && let Some(tail) = key.strip_prefix(r"\\")
        {
            return Ok(PathBuf::from(format!(r"\\?\UNC\{tail}")));
        }
        resolve_path_links(path)
    }

    fn read_file(&self, request: FileContentRequest) -> Option<ReadFileFuture> {
        let result = share_file_content(&request);
        Some(Box::pin(async move { result }))
    }

    fn file_identity(&self, path: &Path) -> Result<FileIdentity, HostErrorTag> {
        let key = windows_key(path);
        if key == SHARE_NOTE_CANONICAL {
            return Ok(FileIdentity {
                device: SHARE_DEVICE_ID,
                file_id: SHARE_NOTE_FILE_ID,
            });
        }
        if key == SHARE_LARGE_CANONICAL {
            return Ok(FileIdentity {
                device: SHARE_DEVICE_ID,
                file_id: SHARE_LARGE_FILE_ID,
            });
        }
        Err(HostErrorTag::FileReadFailed)
    }
}

#[cfg(windows)]
fn assert_share_note_reply(response: &Response, expected_file_path: &str) {
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "reply");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["file_path"], expected_file_path);
    assert_eq!(payload["contents"], SHARE_NOTE_TEXT);
    assert_eq!(payload["size_in_bytes"], SHARE_NOTE_TEXT.len() as u64);
    assert_eq!(payload["is_truncated"], false);
    assert!(payload.get("is_read_only").is_none());
}

#[cfg(windows)]
fn assert_share_large_reply(response: &Response) {
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "reply");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["is_truncated"], true);
    assert_eq!(payload["size_in_bytes"], LARGE_FILE_SIZE_BYTES as u64);
    let contents = payload["contents"].as_str().expect("contents string");
    assert_eq!(contents.len(), CONTENT_LIMIT_BYTES);
}

#[cfg(windows)]
fn assert_share_escape(port: u16, counters: &raktar_server::http::FileContentCounters) {
    counters.reset();
    let response = post_content(port, SESSION_TOKEN, SHARE_PROJECT_FOLDER, SHARE_ESCAPE_FULL);
    let payload = assert_error_payload(
        &response,
        "path-outside-folder",
        &["escape-476-dir", "escape-secret-476.txt"],
    );
    assert!(payload["details"].get("resolved_path").is_none());
    assert_eq!(counters.total_calls(), 0);
}

// Area 16, A20, B28, B58, B59, E4, E6 (recount row 16-A20-05).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a20_05_windows_network_share_project_reads_relative_and_full_paths() {
    install_log_capture();
    let hook = FileContentHook::counting().with_backend(Arc::new(WindowsShareBackend));
    let counters = hook.counters();
    let rig = spawn_rig("task-476-16-a20-05", hook).await;

    let relative = post_content(
        rig.port,
        SESSION_TOKEN,
        SHARE_PROJECT_FOLDER,
        SHARE_NOTE_RELATIVE,
    );
    assert_share_note_reply(&relative, SHARE_NOTE_RELATIVE);

    let full = post_content(
        rig.port,
        SESSION_TOKEN,
        SHARE_PROJECT_FOLDER,
        SHARE_NOTE_FULL,
    );
    assert_share_note_reply(&full, SHARE_NOTE_FULL);

    let forward_slash = post_content(
        rig.port,
        SESSION_TOKEN,
        SHARE_PROJECT_FOLDER,
        SHARE_NOTE_FORWARD_SLASH,
    );
    assert_share_note_reply(&forward_slash, SHARE_NOTE_FORWARD_SLASH);

    let large = post_content(
        rig.port,
        SESSION_TOKEN,
        SHARE_PROJECT_FOLDER,
        SHARE_LARGE_RELATIVE,
    );
    assert_share_large_reply(&large);

    assert_share_escape(rig.port, &counters);
    rig.shutdown().await;
}

#[cfg(windows)]
fn assert_zero_calls(counters: &raktar_server::http::FileContentCounters) {
    assert_eq!(counters.resolve_calls(), 0);
    assert_eq!(counters.read_calls(), 0);
    assert_eq!(counters.identity_calls(), 0);
    assert_eq!(counters.total_calls(), 0);
}

#[cfg(windows)]
fn assert_windows_zero_call_refusal(
    port: u16,
    folder: &str,
    file_path: &str,
    leaked: &[&str],
    counters: &raktar_server::http::FileContentCounters,
) {
    let response = post_content(port, SESSION_TOKEN, folder, file_path);
    let payload = assert_error_payload(&response, "path-outside-folder", leaked);
    assert!(payload["details"].get("resolved_path").is_none());
    assert_zero_calls(counters);
}

// Area 16, A20, B58, B59, B63, E6 (recount row 16-A20-03).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b58_b59_b63_e6_16_a20_03_windows_network_folder_refuses_escape_and_bare_roots() {
    install_log_capture();
    let hook = FileContentHook::counting().with_backend(Arc::new(WindowsShareBackend));
    let counters = hook.counters();
    let rig = spawn_rig("bug-742-f2-16-a20-03", hook).await;

    for file_path in SHARE_ROOTED_OUTSIDE_CASES {
        assert_windows_zero_call_refusal(
            rig.port,
            SHARE_PROJECT_FOLDER,
            file_path,
            &["other-742-dir", "secret-742.txt"],
            &counters,
        );
    }
    for (folder, file_path) in DEGENERATED_WINDOWS_CASES {
        assert_windows_zero_call_refusal(
            rig.port,
            folder,
            file_path,
            &[file_path, "win.ini"],
            &counters,
        );
    }
    for file_path in VERBATIM_UNC_ESCAPE_CASES {
        assert_windows_zero_call_refusal(
            rig.port,
            VERBATIM_UNC_FOLDER,
            file_path,
            &["other-742-dir", "secret-742.txt"],
            &counters,
        );
    }
    for file_path in [
        SHARE_NOTE_FULL,
        SHARE_NOTE_FORWARD_SLASH,
        SHARE_ROOTED_INSIDE,
    ] {
        counters.reset();
        let response = post_content(rig.port, SESSION_TOKEN, SHARE_PROJECT_FOLDER, file_path);
        assert_share_note_reply(&response, file_path);
        assert!(counters.resolve_calls() > 0);
        assert_eq!(counters.read_calls(), 1);
        assert_eq!(counters.identity_calls(), 1);
    }
    rig.shutdown().await;
}

#[cfg(windows)]
struct VerbatimLinkCase {
    folder: String,
    resolved: PathBuf,
    folder_override: Option<(PathBuf, PathBuf)>,
}

#[cfg(windows)]
fn windows_non_canonical_verbatim_cases(project: &Path) -> Vec<VerbatimLinkCase> {
    let project_text = path_text(project);
    let drive = project_text.get(..2).unwrap_or("C:");
    let share_override = Some((
        PathBuf::from(SHARE_PROJECT_FOLDER),
        PathBuf::from(SHARE_PROJECT_CANONICAL),
    ));
    vec![
        VerbatimLinkCase {
            folder: SHARE_PROJECT_FOLDER.to_string(),
            resolved: PathBuf::from(SHARE_NON_CANONICAL_VERBATIM),
            folder_override: share_override,
        },
        VerbatimLinkCase {
            folder: project_text.clone(),
            resolved: PathBuf::from(format!(r"\\?\{project_text}\..\outside\a.md")),
            folder_override: None,
        },
        VerbatimLinkCase {
            folder: project_text.clone(),
            resolved: PathBuf::from(format!(r"\\?\{drive}")),
            folder_override: None,
        },
        VerbatimLinkCase {
            folder: project_text.clone(),
            resolved: PathBuf::from(format!("//?/{}/a.md", project_text.replace('\\', "/"))),
            folder_override: None,
        },
    ]
}

// Area 16, A20, A21, A25, B60, E7 (recount row 16-A20-03).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn area_16_b60_e7_16_a20_03_windows_non_canonical_verbatim_link_fails() {
    install_log_capture();
    let probe = spawn_rig("bug-742-r4-f2-probe", FileContentHook::counting()).await;
    let project = probe.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    for (index, case) in windows_non_canonical_verbatim_cases(&project)
        .into_iter()
        .enumerate()
    {
        assert_scripted_link_e7_refusal(
            &format!("bug-742-r4-f2-run-{index}"),
            &case.folder,
            case.resolved,
            case.folder_override,
            None,
        )
        .await;
    }
    probe.shutdown().await;
}

#[cfg(windows)]
struct MappedDriveBackend;

#[cfg(windows)]
impl FileContentBackend for MappedDriveBackend {
    fn resolve_links(&self, path: &Path) -> Result<PathBuf, PathResolveError> {
        if windows_key(path) == windows_key(Path::new(MAPPED_DRIVE_PATH)) {
            return Ok(PathBuf::from(MAPPED_TARGET_CANONICAL));
        }
        resolve_path_links(path)
    }

    fn read_file(&self, request: FileContentRequest) -> Option<ReadFileFuture> {
        let key = windows_key(Path::new(&request.path));
        let result = if key == windows_key(Path::new(MAPPED_TARGET_CANONICAL)) {
            Ok(FileContent {
                size_in_bytes: MAPPED_TEXT.len() as u64,
                identity: FileIdentity {
                    device: MAPPED_DEVICE_ID,
                    file_id: MAPPED_FILE_ID,
                },
                bytes: MAPPED_TEXT.as_bytes().to_vec(),
            })
        } else {
            Err(HostErrorTag::FileReadFailed)
        };
        Some(Box::pin(async move { result }))
    }

    fn file_identity(&self, path: &Path) -> Result<FileIdentity, HostErrorTag> {
        if windows_key(path) == windows_key(Path::new(MAPPED_TARGET_CANONICAL)) {
            return Ok(FileIdentity {
                device: MAPPED_DEVICE_ID,
                file_id: MAPPED_FILE_ID,
            });
        }
        Err(HostErrorTag::FileReadFailed)
    }
}

// Area 16, A21, A25, B61 (recount rows 16-A21-05, 16-A25-04).
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_476_16_a21_05_a25_04_mapped_network_drive_absolute_path_reads_file() {
    install_log_capture();
    let hook = FileContentHook::counting().with_backend(Arc::new(MappedDriveBackend));
    let counters = hook.counters();
    let rig = spawn_rig("task-476-16-a21-05", hook).await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");

    let response = post_content(
        rig.port,
        SESSION_TOKEN,
        &path_text(&project),
        MAPPED_DRIVE_PATH,
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(body["version"], 1);
    assert_eq!(body["kind"], "reply");
    assert_eq!(body["name"], FILE_CONTENT_READ);
    let payload = &body["payload"];
    assert_eq!(payload["file_path"], MAPPED_DRIVE_PATH);
    assert_eq!(payload["contents"], MAPPED_TEXT);
    assert_eq!(payload["size_in_bytes"], MAPPED_TEXT.len() as u64);
    assert_eq!(payload["is_truncated"], false);
    assert!(payload.get("is_read_only").is_none());
    assert_eq!(counters.read_calls(), 1);
    assert_eq!(counters.identity_calls(), 1);
    rig.shutdown().await;
}
