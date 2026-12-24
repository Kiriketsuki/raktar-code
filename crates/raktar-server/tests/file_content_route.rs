mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use common::catalog::{BASE_SECONDS, test_clock};
use common::http::{Response, envelope, request, start_session};
use common::rig::Rig;
use common::{
    ServerProcess, TempHome, WAIT_TIMEOUT, assert_ready_line, derive_token, free_loopback_port,
    launch_line, spawn_server, unique_secret,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_server::state_home;
use raktar_server::value_records::{self, VALUE_RECORDS_FOLDER};
use raktar_wire::FILE_CONTENT_READ;
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const CONTENT_LIMIT_BYTES: usize = 1024 * 1024;
const MAX_FILE_PATH_CHARS: usize = 4096;
const SESSION_TOKEN: &str = "file-session";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 10_000;
const FILES_SCOPE: &[&str] = &["files-read"];
const READ_PATH: &str = "/v1/files/content";
const ERROR_TAG: &str = "invalid-request";
const LOCAL_READ_TIME_LIMIT: Duration = Duration::from_secs(30);

struct RealServer {
    process: ServerProcess,
    _root: TempHome,
    person_home: PathBuf,
    state_home_path: PathBuf,
    port: u16,
    session: String,
}

async fn start_rig(name: &str, scopes: &[&str]) -> (Rig, String) {
    let rig = Rig::spawn(name, test_clock()).await.ready().await;
    rig.state
        .install_test_session(SESSION_TOKEN, scopes, SESSION_EXPIRY)
        .await;
    (rig, SESSION_TOKEN.to_string())
}

fn temp_project_folder(rig: &Rig, name: &str) -> PathBuf {
    let path = rig.home.path.join(name);
    fs::create_dir_all(&path).expect("create project folder");
    path
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn read_payload(port: u16, session: &str, payload: Value) -> Response {
    let body = envelope("command", Some("read-1"), FILE_CONTENT_READ, payload);
    let authorization = format!("Bearer {session}");
    request(
        port,
        "POST",
        READ_PATH,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}

fn read_file(port: u16, session: &str, folder: &str, file_path: &str) -> Response {
    read_payload(
        port,
        session,
        json!({"folder": folder, "file_path": file_path}),
    )
}

fn read_absolute(port: u16, session: &str, folder: &Path, file: &Path) -> Response {
    read_file(port, session, &path_text(folder), &path_text(file))
}

fn assert_reply(
    response: &Response,
    file_path: &str,
    contents: &str,
    size: u64,
    truncated: bool,
) -> Value {
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], "read-1");
    assert_eq!(envelope["name"], FILE_CONTENT_READ);
    let payload = &envelope["payload"];
    assert_eq!(payload["file_path"], file_path);
    assert_eq!(payload["contents"], contents);
    assert_eq!(payload["size_in_bytes"].as_u64(), Some(size));
    assert_eq!(payload["is_truncated"].as_bool(), Some(truncated));
    payload.clone()
}

fn assert_read_error(response: &Response, reason: &str) -> Value {
    assert_eq!(response.status, 400);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], FILE_CONTENT_READ);
    let payload = &envelope["payload"];
    assert_eq!(payload["tag"], ERROR_TAG);
    assert_eq!(payload["details"]["reason"], reason);
    for field in [
        "file_path",
        "contents",
        "size_in_bytes",
        "is_truncated",
        "is_read_only",
    ] {
        assert!(payload.get(field).is_none(), "error carries {field}");
    }
    payload.clone()
}

fn assert_scope_denied(response: &Response) {
    assert_eq!(response.status, 403);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], FILE_CONTENT_READ);
    let payload = &envelope["payload"];
    assert_eq!(payload["tag"], "scope-denied");
    assert_eq!(payload["details"]["required_scope"], "files-read");
    assert!(payload.get("contents").is_none());
}

fn start_real_server(label: &str) -> RealServer {
    let root = TempHome::new(label);
    let person_home = root.path.join("person-home");
    fs::create_dir_all(&person_home).expect("create person home");
    let state_home_path = person_home.join("state");
    let port = free_loopback_port(HOST);
    let secret = unique_secret("file-secret");
    let token = derive_token(&secret);
    let message = launch_line(&state_home_path, HOST, port, &secret, &token);
    let home_text = path_text(&person_home);
    let mut process = spawn_server(
        Some(&message),
        &[
            ("HOME", home_text.as_str()),
            ("USERPROFILE", home_text.as_str()),
        ],
    );
    let line = process.wait_for_readiness_line(WAIT_TIMEOUT);
    assert_ready_line(&line);
    let started = start_session(port, &token);
    assert_eq!(started.status, 200);
    let session = started.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    RealServer {
        process,
        _root: root,
        person_home,
        state_home_path,
        port,
        session,
    }
}

struct FileLink {
    path: PathBuf,
}

impl FileLink {
    fn create(target: &Path, link: &Path) -> io::Result<Self> {
        create_file_link(target, link)?;
        Ok(Self {
            path: link.to_path_buf(),
        })
    }
}

impl Drop for FileLink {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn create_file_link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn create_file_link(target: &Path, link: &Path) -> io::Result<()> {
    let status = Command::new("cmd")
        .args(["/C", "mklink"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        return Ok(());
    }
    std::os::windows::fs::symlink_file(target, link)
}

fn link_or_skip(target: &Path, link: &Path) -> Option<FileLink> {
    match FileLink::create(target, link) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("skipping file link check: {error}");
            None
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_b28_e4_e5_empty_normal_and_large_reads() {
    let (rig, session) = start_rig("file-a4", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let normal = project.join("note.md");
    fs::write(&normal, "hello\nworld").expect("write normal file");
    let before = fs::read(&normal).expect("read normal file");
    let response = read_file(rig.port, &session, &folder, "note.md");
    let payload = assert_reply(&response, "note.md", "hello\nworld", 11, false);
    assert!(payload.get("is_read_only").is_none());
    assert_eq!(fs::read(&normal).expect("file after read"), before);
    fs::write(project.join("empty.txt"), b"").expect("write empty file");
    let response = read_file(rig.port, &session, &folder, "empty.txt");
    assert_reply(&response, "empty.txt", "", 0, false);
    let large = "a".repeat(CONTENT_LIMIT_BYTES + 10);
    fs::write(project.join("large.txt"), &large).expect("write large file");
    let response = read_file(rig.port, &session, &folder, "large.txt");
    let expected = "a".repeat(CONTENT_LIMIT_BYTES);
    let payload = assert_reply(
        &response,
        "large.txt",
        &expected,
        (CONTENT_LIMIT_BYTES + 10) as u64,
        true,
    );
    assert_eq!(
        payload["contents"].as_str().map(str::len),
        Some(CONTENT_LIMIT_BYTES)
    );
    assert!(response.body.len() > CONTENT_LIMIT_BYTES);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b28_e4_route_cut_never_splits_a_character() {
    let (rig, session) = start_rig("file-cut", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let mut bytes = vec![b'a'; CONTENT_LIMIT_BYTES - 1];
    bytes.extend_from_slice("é".as_bytes());
    bytes.extend_from_slice(b"zz");
    let size = bytes.len();
    fs::write(project.join("cut.txt"), &bytes).expect("write cut file");
    let response = read_file(rig.port, &session, &folder, "cut.txt");
    let expected = "a".repeat(CONTENT_LIMIT_BYTES - 1);
    let payload = assert_reply(&response, "cut.txt", &expected, size as u64, true);
    assert_eq!(
        payload["contents"].as_str().map(str::len),
        Some(CONTENT_LIMIT_BYTES - 1)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b23_b29_b64_missing_folder_binary_bom_and_missing_field() {
    let (rig, session) = start_rig("file-a5", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let missing = read_file(rig.port, &session, &folder, "missing.md");
    assert_read_error(&missing, "file-access-failed");
    fs::create_dir_all(project.join("sub")).expect("create sub folder");
    let directory = read_file(rig.port, &session, &folder, "sub");
    assert_read_error(&directory, "not-a-file");
    fs::write(project.join("zero.bin"), b"a\0b").expect("write zero file");
    let zero = read_file(rig.port, &session, &folder, "zero.bin");
    assert_read_error(&zero, "unreadable-as-text");
    fs::write(project.join("bad.txt"), [0xFF, 0xFE]).expect("write bad utf8 file");
    let bad = read_file(rig.port, &session, &folder, "bad.txt");
    assert_read_error(&bad, "unreadable-as-text");
    let bom_bytes = [0xEF, 0xBB, 0xBF, b'h', b'i'];
    fs::write(project.join("bom.txt"), bom_bytes).expect("write bom file");
    let response = read_file(rig.port, &session, &folder, "bom.txt");
    assert_reply(&response, "bom.txt", "hi", 5, false);
    let missing_field = read_payload(rig.port, &session, json!({"folder": folder}));
    assert_read_error(&missing_field, "file-access-failed");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b23_b29_unix_named_pipe_and_unreadable_file() {
    let (rig, session) = start_rig("file-a5-unix", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let pipe = project.join("pipe");
    let status = Command::new("mkfifo").arg(&pipe).status();
    let Ok(status) = status else {
        return;
    };
    if !status.success() {
        return;
    }
    let started = Instant::now();
    let response = read_file(rig.port, &session, &folder, "pipe");
    assert_read_error(&response, "not-a-file");
    assert!(started.elapsed() < LOCAL_READ_TIME_LIMIT);
    let locked = project.join("locked.txt");
    fs::write(&locked, b"locked").expect("write locked file");
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(&locked).expect("metadata").permissions();
    permissions.set_mode(0o000);
    fs::set_permissions(&locked, permissions).expect("set permissions");
    let response = read_file(rig.port, &session, &folder, "locked.txt");
    assert_read_error(&response, "file-access-failed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_b24_b25_b26_b29_relative_and_absolute_reads() {
    let (rig, session) = start_rig("file-a6", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let notes = project.join("notes");
    fs::create_dir_all(&notes).expect("create notes folder");
    let inside = notes.join("a.md");
    fs::write(&inside, "inside text").expect("write inside file");
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    let outside_file = outside.join("a.md");
    fs::write(&outside_file, "outside text").expect("write outside file");
    let before = fs::read(&inside).expect("read inside file");
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, "./notes/../notes/a.md");
    let payload = assert_reply(&response, "notes/a.md", "inside text", 11, false);
    assert!(payload.get("is_read_only").is_none());
    assert_eq!(fs::read(&inside).expect("file after read"), before);
    let absolute = path_text(&outside_file);
    let response = read_file(rig.port, &session, &folder, &absolute);
    let payload = assert_reply(&response, &absolute, "outside text", 12, false);
    assert!(payload.get("is_read_only").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e6_b26_relative_path_leaves_or_names_folder() {
    let (rig, session) = start_rig("file-e6-relative", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    for file_path in ["../outside/a.md", ".", "notes/.."] {
        let response = read_file(rig.port, &session, &folder, file_path);
        let payload = assert_read_error(&response, "path-outside-folder");
        assert!(payload["details"].get("resolved_path").is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e20_b26_relative_link_outside_folder_is_read_only() {
    let (rig, session) = start_rig("file-e20", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    let target = outside.join("a.txt");
    fs::write(&target, "linked text").expect("write outside file");
    let link = project.join("link.txt");
    let Some(_guard) = link_or_skip(&target, &link) else {
        return;
    };
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, "link.txt");
    let payload = assert_reply(&response, "link.txt", "linked text", 11, false);
    assert_eq!(payload["is_read_only"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e19_b24_long_path_fails_validation_only_over_bound() {
    let (rig, session) = start_rig("file-e19", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let at_limit = "a".repeat(MAX_FILE_PATH_CHARS);
    let response = read_file(rig.port, &session, &folder, &at_limit);
    assert_read_error(&response, "file-access-failed");
    let over = "a".repeat(MAX_FILE_PATH_CHARS + 1);
    let response = read_file(rig.port, &session, &folder, &over);
    assert_eq!(response.status, 400);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], FILE_CONTENT_READ);
    assert_eq!(envelope["payload"]["tag"], "invalid-request");
    assert!(envelope["payload"].get("contents").is_none());
    assert!(envelope["payload"].get("file_path").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e8_b24_missing_files_read_scope_is_denied() {
    let (rig, session) = start_rig("file-e8", &["state-read"]).await;
    let project = temp_project_folder(&rig, "project");
    fs::write(project.join("a.md"), "text").expect("write file");
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, "a.md");
    assert_scope_denied(&response);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_b27_home_marker_reads_file() {
    let server = start_real_server("file-home");
    let notes = server.person_home.join("notes");
    fs::create_dir_all(&notes).expect("create home notes");
    fs::write(notes.join("a.md"), "home text").expect("write home file");
    let project = server.person_home.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let folder = path_text(&project);
    let response = read_file(server.port, &server.session, &folder, "~/notes/a.md");
    let payload = assert_reply(&response, "~/notes/a.md", "home text", 9, false);
    assert!(payload.get("is_read_only").is_none());
    drop(server.process);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn order_b59_b56_b55_b29_checks_before_open() {
    let (rig, session) = start_rig("file-order", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    let target = outside.join("a.txt");
    fs::write(&target, "outside").expect("write outside file");
    let link = project.join("outside-link.txt");
    let Some(_guard) = link_or_skip(&target, &link) else {
        return;
    };
    let folder = path_text(&project);
    let escape = read_file(rig.port, &session, &folder, "../outside/a.txt");
    assert_read_error(&escape, "path-outside-folder");
    let started = Instant::now();
    let network = read_file(rig.port, &session, &folder, r"\\server\share\a.md");
    assert!(started.elapsed() < LOCAL_READ_TIME_LIMIT);
    assert_read_error(&network, "path-outside-folder");
    let db = state_home::database_path(&rig.home.path);
    let direct = read_absolute(rig.port, &session, &rig.home.path, &db);
    assert_read_error(&direct, "path-outside-folder");
    let db_link = project.join("db-link");
    if let Some(_db_guard) = link_or_skip(&db, &db_link) {
        let linked = read_file(rig.port, &session, &folder, "db-link");
        assert_read_error(&linked, "path-outside-folder");
    }
    let resolved = read_file(rig.port, &session, &folder, "outside-link.txt");
    let payload = assert_reply(&resolved, "outside-link.txt", "outside", 7, false);
    assert_eq!(payload["is_read_only"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b55_b56_e6_protected_database_paths() {
    let server = start_real_server("file-a18");
    let state_home_path = server.state_home_path.clone();
    let db = state_home::database_path(&state_home_path);
    assert!(db.is_file(), "database exists");
    let project = server.person_home.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let folder = path_text(&project);
    let db_text = path_text(&db);
    let direct = read_file(server.port, &server.session, &folder, &db_text);
    assert_read_error(&direct, "path-outside-folder");
    let state_folder = path_text(&state_home_path);
    let relative = read_file(
        server.port,
        &server.session,
        &state_folder,
        state_home::STATE_DB_FILE_NAME,
    );
    assert_read_error(&relative, "path-outside-folder");
    let marker = format!("~/state/{}", state_home::STATE_DB_FILE_NAME);
    let home_read = read_file(server.port, &server.session, &folder, &marker);
    assert_read_error(&home_read, "path-outside-folder");
    let journal = state_home::database_journal_paths(&state_home_path)
        .into_iter()
        .find(|path| path.exists())
        .expect("journal file exists");
    let journal_read = read_absolute(server.port, &server.session, &state_home_path, &journal);
    assert_read_error(&journal_read, "path-outside-folder");
    let copy = state_home_path.join("state.db.bak");
    fs::copy(&db, &copy).expect("copy database");
    let copy_read = read_absolute(server.port, &server.session, &state_home_path, &copy);
    assert_read_error(&copy_read, "path-outside-folder");
    let lock = state_home::lock_file_path(&state_home_path);
    let lock_read = read_absolute(server.port, &server.session, &state_home_path, &lock);
    assert_read_error(&lock_read, "path-outside-folder");
    drop(server.process);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b56_e6_link_to_database_is_protected() {
    let server = start_real_server("file-a18-link");
    let project = server.person_home.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let db = state_home::database_path(&server.state_home_path);
    let link = project.join("db-link");
    let Some(_guard) = link_or_skip(&db, &link) else {
        return;
    };
    let folder = path_text(&project);
    let response = read_file(server.port, &server.session, &folder, "db-link");
    assert_read_error(&response, "path-outside-folder");
    drop(server.process);
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b55_e6_macos_dev_fd_entry_is_protected() {
    let (rig, session) = start_rig("file-a18-macos", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, "/dev/fd/0");
    assert_read_error(&response, "path-outside-folder");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a26_b70_unix_drive_letter_path_is_relative_and_fails() {
    let (rig, session) = start_rig("file-a26-unix", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, r"C:\notes\a.md");
    let payload = assert_read_error(&response, "file-access-failed");
    assert!(payload["details"].get("resolved_path").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b55_b57_e6_sensitive_records_and_settings_file() {
    let (rig, session) = start_rig("file-a19", FILES_SCOPE).await;
    let home = rig.home.path.clone();
    value_records::write_value_record(
        &home,
        LOCAL_PROVIDER_ID,
        "RAKTAR_TEST_SECRET",
        "secret-value",
    )
    .expect("write value record");
    let record = value_records::value_record_path(&home, LOCAL_PROVIDER_ID, "RAKTAR_TEST_SECRET");
    let folder = path_text(&home);
    let record_read = read_file(rig.port, &session, &folder, &path_text(&record));
    assert_read_error(&record_read, "path-outside-folder");
    let temp_record = home.join(VALUE_RECORDS_FOLDER).join(".tmp-half-written");
    fs::write(&temp_record, b"half").expect("write temp record");
    let temp_read = read_file(rig.port, &session, &folder, &path_text(&temp_record));
    assert_read_error(&temp_read, "path-outside-folder");
    let settings = home.join("settings.json");
    let text = "{\"display_name\":\"Desk\"}";
    fs::write(&settings, text).expect("write settings file");
    let settings_read = read_file(rig.port, &session, &folder, &path_text(&settings));
    assert_reply(
        &settings_read,
        &path_text(&settings),
        text,
        text.len() as u64,
        false,
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a20_b58_b59_e6_network_paths_fail_without_contact() {
    let (rig, session) = start_rig("file-a20", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let folder = path_text(&project);
    for file_path in [
        r"\\server\share\a.md",
        "//server/share/a.md",
        r"\\server\share\project\..\outside\a.md",
    ] {
        let started = Instant::now();
        let response = read_file(rig.port, &session, &folder, file_path);
        assert!(started.elapsed() < LOCAL_READ_TIME_LIMIT);
        let payload = assert_read_error(&response, "path-outside-folder");
        assert!(payload["details"].get("resolved_path").is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a21_b62_e20_local_link_and_absolute_reads() {
    let (rig, session) = start_rig("file-a21", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    let target = outside.join("a.txt");
    fs::write(&target, "mounted text").expect("write outside file");
    let folder = path_text(&project);
    let absolute = path_text(&target);
    let response = read_file(rig.port, &session, &folder, &absolute);
    let payload = assert_reply(&response, &absolute, "mounted text", 12, false);
    assert!(payload.get("is_read_only").is_none());
    let link = project.join("link.txt");
    let Some(_guard) = link_or_skip(&target, &link) else {
        return;
    };
    let response = read_file(rig.port, &session, &folder, "link.txt");
    let payload = assert_reply(&response, "link.txt", "mounted text", 12, false);
    assert_eq!(payload["is_read_only"], true);
}

#[cfg(windows)]
fn slash_drive_form(path: &Path) -> Option<String> {
    let text = path.to_string_lossy();
    let (drive, rest) = text.split_once(':')?;
    let mut chars = drive.chars();
    let letter = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let rest = rest.trim_start_matches(['\\', '/']).replace('\\', "/");
    Some(format!("/{}/{}", letter.to_ascii_lowercase(), rest))
}

#[cfg(windows)]
fn windows_short_path(path: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let command = format!("for %I in (\"{}\") do @echo %~sI", path.display());
    let mut process = Command::new("cmd");
    process.arg("/C").raw_arg(command);
    let output = process.output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    let original = path_text(path);
    if text.is_empty() || text.eq_ignore_ascii_case(&original) {
        return None;
    }
    Some(text)
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a22_b63_windows_slash_drive_path_reads_file() {
    let (rig, session) = start_rig("file-a22", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let file = rig.home.path.join("drive-text.txt");
    fs::write(&file, "drive text").expect("write drive file");
    let Some(slash) = slash_drive_form(&file) else {
        return;
    };
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, &slash);
    assert_reply(&response, &slash, "drive text", 10, false);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a26_b63_windows_slash_path_without_drive_uses_folder_drive() {
    let (rig, session) = start_rig("file-a26", FILES_SCOPE).await;
    let project = temp_project_folder(&rig, "project");
    let sub = project.join("sub");
    fs::create_dir_all(&sub).expect("create sub folder");
    let file = sub.join("a.txt");
    fs::write(&file, "root text").expect("write root file");
    let full = path_text(&file);
    let (_, rest) = full.split_once(':').expect("drive prefix");
    let folder = path_text(&project);
    let response = read_file(rig.port, &session, &folder, rest);
    assert_reply(&response, rest, "root text", 9, false);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b56_e6_windows_uppercase_database_path() {
    let server = start_real_server("file-a18-case");
    let project = server.person_home.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let db = state_home::database_path(&server.state_home_path);
    let uppercase = path_text(&db).to_ascii_uppercase();
    let folder = path_text(&project);
    let response = read_file(server.port, &server.session, &folder, &uppercase);
    assert_read_error(&response, "path-outside-folder");
    drop(server.process);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a18_b56_e6_windows_short_database_path() {
    let server = start_real_server("file-a18-short");
    let project = server.person_home.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let db = state_home::database_path(&server.state_home_path);
    let Some(short) = windows_short_path(&db) else {
        eprintln!("skipping Windows short path check: no short path is available");
        return;
    };
    let folder = path_text(&project);
    let response = read_file(server.port, &server.session, &folder, &short);
    assert_read_error(&response, "path-outside-folder");
    drop(server.process);
}
