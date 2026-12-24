mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::catalog::{BASE_SECONDS, test_clock};
use common::http::{Response, envelope, request, start_session};
use common::rig::Rig;
use common::{
    ServerProcess, TempHome, WAIT_TIMEOUT, assert_ready_line, derive_token, free_loopback_port,
    spawn_ready_reports_in_folder_with_env, unique_secret,
};
use raktar_server::startup_paths::record_startup_paths;
use raktar_wire::FILE_DIFF_READ;
use serde_json::{Value, json};

const SESSION_TOKEN: &str = "file-diff-session";
const SESSION_EXPIRY: i64 = BASE_SECONDS + 10_000;
const FILES_SCOPE: &[&str] = &["files-read"];
const DIFF_PATH: &str = "/v1/files/diff";

struct TestRepo {
    root: PathBuf,
}

impl TestRepo {
    fn new(rig: &Rig, name: &str) -> Self {
        Self::at(rig.home.path.join(name))
    }

    fn at(root: PathBuf) -> Self {
        fs::create_dir_all(&root).expect("create repo folder");
        let repo = Self { root };
        repo.git(&["init", "-q"]);
        repo.git(&["config", "user.email", "test@example.com"]);
        repo.git(&["config", "user.name", "Test"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write(&self, name: &str, content: &[u8]) {
        let path = self.root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent folder");
        }
        fs::write(path, content).expect("write repo file");
    }

    fn write_text(&self, name: &str, text: &str) {
        self.write(name, text.as_bytes());
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn folder_text(&self) -> String {
        path_text(&self.root)
    }
}

struct RepoSnapshot {
    content: Vec<u8>,
    branch: String,
    head: String,
    staged: String,
}

impl TestRepo {
    fn snapshot(&self, file: &str) -> RepoSnapshot {
        RepoSnapshot {
            content: fs::read(self.root.join(file)).unwrap_or_default(),
            branch: self.git(&["symbolic-ref", "--short", "HEAD"]),
            head: self.git(&["rev-parse", "HEAD"]),
            staged: self.git(&["diff", "--cached"]),
        }
    }

    fn assert_unchanged(&self, file: &str, before: &RepoSnapshot) {
        let after = self.snapshot(file);
        assert_eq!(after.content, before.content);
        assert_eq!(after.branch, before.branch);
        assert_eq!(after.head, before.head);
        assert_eq!(after.staged, before.staged);
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

async fn start_rig(name: &str, scopes: &[&str]) -> (Rig, String) {
    let rig = Rig::spawn(name, test_clock()).await.ready().await;
    rig.state
        .install_test_session(SESSION_TOKEN, scopes, SESSION_EXPIRY)
        .await;
    (rig, SESSION_TOKEN.to_string())
}

async fn allow_start_folder(rig: &Rig, folder: &Path) {
    let handle = rig.system.handle();
    let result = tokio::time::timeout(WAIT_TIMEOUT, record_startup_paths(&handle, folder, false))
        .await
        .expect("startup report timeout");
    result.expect("record startup report");
}

fn diff_request(port: u16, session: &str, payload: Value) -> Response {
    let body = envelope("command", Some("diff-1"), FILE_DIFF_READ, payload);
    let authorization = format!("Bearer {session}");
    request(
        port,
        "POST",
        DIFF_PATH,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ],
        Some(&body),
    )
}

fn request_file(port: u16, session: &str, folder: &Path, file_path: &str) -> Response {
    diff_request(
        port,
        session,
        json!({"folder": path_text(folder), "file_path": file_path}),
    )
}

fn request_absolute(port: u16, session: &str, folder: &Path, target: &Path) -> Response {
    request_file(port, session, folder, &path_text(target))
}

fn assert_reply(response: &Response) -> Value {
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["id"], "diff-1");
    assert_eq!(envelope["name"], FILE_DIFF_READ);
    envelope["payload"].clone()
}

fn assert_no_change(payload: &Value) {
    assert!(payload.get("file_change").is_some_and(Value::is_null));
    assert_eq!(payload.get("patch").and_then(Value::as_str), Some(""));
    assert_eq!(
        payload.get("is_truncated").and_then(Value::as_bool),
        Some(false)
    );
}

fn assert_change(payload: &Value, path: &str, kind: &str, added: u64, removed: u64) {
    let change = &payload["file_change"];
    assert_eq!(change["path"], path);
    assert_eq!(change["change_kind"], kind);
    assert_eq!(change["added_lines"].as_u64(), Some(added));
    assert_eq!(change["removed_lines"].as_u64(), Some(removed));
}

fn assert_error(response: &Response, reason: &str) -> Value {
    assert_eq!(response.status, 400);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], FILE_DIFF_READ);
    let payload = &envelope["payload"];
    assert_eq!(payload["tag"], "invalid-request");
    assert_eq!(payload["details"]["reason"], reason);
    for field in ["file_change", "patch", "is_truncated"] {
        assert!(payload.get(field).is_none(), "error carries {field}");
    }
    payload.clone()
}

fn assert_scope_denied(response: &Response) {
    assert_eq!(response.status, 403);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], FILE_DIFF_READ);
    let payload = &envelope["payload"];
    assert_eq!(payload["tag"], "scope-denied");
    assert_eq!(payload["details"]["required_scope"], "files-read");
    assert!(payload.get("patch").is_none());
}

struct RealServer {
    _process: ServerProcess,
    _home: TempHome,
    port: u16,
    session: String,
}

impl RealServer {
    fn start(label: &str, folder: &Path, env: &[(&str, &str)]) -> Self {
        let home = TempHome::new(label);
        let port = free_loopback_port("127.0.0.1");
        let secret = unique_secret("file-diff-secret");
        let token = derive_token(&secret);
        let (process, _, line) = spawn_ready_reports_in_folder_with_env(
            &home.path,
            Some(folder),
            "127.0.0.1",
            port,
            &secret,
            &token,
            env,
        );
        assert_ready_line(&line);
        let port = process.port();
        let started = start_session(port, &token);
        assert_eq!(started.status, 200, "{:?}", started.json());
        let session = started.json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();
        Self {
            _process: process,
            _home: home,
            port,
            session,
        }
    }
}

#[cfg(windows)]
fn create_folder_link(target: &Path, link: &Path) -> bool {
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status();
    matches!(status, Ok(status) if status.success())
}

#[cfg(unix)]
fn create_folder_link(target: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

struct FolderLink {
    path: PathBuf,
}

impl FolderLink {
    fn create(target: &Path, link: &Path) -> Self {
        assert!(create_folder_link(target, link), "create folder link");
        Self {
            path: link.to_path_buf(),
        }
    }
}

impl Drop for FolderLink {
    fn drop(&mut self) {
        #[cfg(windows)]
        let _ = fs::remove_dir(&self.path);
        #[cfg(unix)]
        let _ = fs::remove_file(&self.path);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_b10_b11_b12_b16_file_diff_route_edited_file_and_repo_unchanged() {
    let (rig, session) = start_rig("file-diff-a4-edit", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("edit.txt", "one\ntwo\nthree\n");
    repo.commit("initial");
    repo.write_text("edit.txt", "one\nTWO\nthree\n");
    repo.git(&["add", "edit.txt"]);
    repo.write_text("edit.txt", "one\nTWO\nthree\nfour\n");
    allow_start_folder(&rig, &repo.root).await;
    let before = repo.snapshot("edit.txt");
    let response = request_file(rig.port, &session, &repo.root, "edit.txt");
    let payload = assert_reply(&response);
    assert_change(&payload, "edit.txt", "changed", 2, 1);
    assert_eq!(payload["file_change"]["previous_path"], Value::Null);
    assert_eq!(payload["is_truncated"], false);
    let patch = payload["patch"].as_str().expect("patch");
    assert!(patch.contains("diff --git a/edit.txt b/edit.txt"));
    assert!(patch.contains("--- a/edit.txt"));
    assert!(patch.contains("+++ b/edit.txt"));
    assert!(patch.contains("+TWO"));
    assert!(patch.contains("+four"));
    repo.assert_unchanged("edit.txt", &before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_b13_b11_b12_rename_diff_route_with_previous_path() {
    let (rig, session) = start_rig("file-diff-a4-rename", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("old.txt", "alpha\nbeta\ngamma\n");
    repo.commit("initial");
    repo.git(&["mv", "old.txt", "new.txt"]);
    repo.write_text("new.txt", "alpha\nBETA\ngamma\ndelta\n");
    allow_start_folder(&rig, &repo.root).await;
    let payload_value =
        json!({"folder": repo.folder_text(), "file_path": "new.txt", "previous_path": "old.txt"});
    let response = diff_request(rig.port, &session, payload_value);
    let payload = assert_reply(&response);
    assert_change(&payload, "new.txt", "renamed", 2, 1);
    assert_eq!(payload["file_change"]["previous_path"], "old.txt");
    let patch = payload["patch"].as_str().expect("patch");
    assert!(patch.contains("a/old.txt"));
    assert!(patch.contains("b/new.txt"));
    assert!(patch.contains("+delta"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b10_missing_files_read_scope_is_denied() {
    let (rig, session) = start_rig("file-diff-scope", &["state-read"]).await;
    let response = request_file(rig.port, &session, &rig.home.path, "note.txt");
    assert_scope_denied(&response);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b11_b12_untracked_file_diff_route_is_added() {
    let (rig, session) = start_rig("file-diff-untracked", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("tracked.txt", "base\n");
    repo.commit("initial");
    repo.write_text("plain.txt", "alpha\nbeta\n");
    allow_start_folder(&rig, &repo.root).await;
    let response = request_file(rig.port, &session, &repo.root, "plain.txt");
    let payload = assert_reply(&response);
    assert_change(&payload, "plain.txt", "added", 2, 0);
    let patch = payload["patch"].as_str().expect("patch");
    assert!(patch.contains("--- /dev/null"));
    assert!(patch.contains("+++ b/plain.txt"));
    assert!(patch.contains("+alpha"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b14_e4_text_and_binary_diff_route() {
    let (rig, session) = start_rig("file-diff-a5", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("text.txt", "first\nsecond\n");
    repo.write("data.bin", &[0, 1, 2, 3, 255, 10]);
    repo.commit("initial");
    repo.write_text("text.txt", "first\nchanged\n");
    repo.write("data.bin", &[0, 9, 8, 7, 0, 255]);
    allow_start_folder(&rig, &repo.root).await;
    let text = assert_reply(&request_file(rig.port, &session, &repo.root, "text.txt"));
    let text_patch = text["patch"].as_str().expect("text patch");
    assert!(text_patch.contains("diff --git a/text.txt b/text.txt"));
    assert!(text_patch.contains("--- a/text.txt"));
    assert!(text_patch.contains("+++ b/text.txt"));
    assert!(text_patch.contains("@@"));
    assert!(text_patch.contains("-second"));
    assert!(text_patch.contains("+changed"));
    let binary = assert_reply(&request_file(rig.port, &session, &repo.root, "data.bin"));
    assert_change(&binary, "data.bin", "changed", 0, 0);
    let binary_patch = binary["patch"].as_str().expect("binary patch");
    assert!(binary_patch.contains("Binary files"), "{binary_patch}");
    assert!(!binary_patch.contains("@@"), "{binary_patch}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_b15_a8_b36_b38_ignore_white_space_toggle_and_default() {
    let (rig, session) = start_rig("file-diff-a6", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("space.txt", "alpha beta\ngamma\n");
    repo.commit("initial");
    repo.write_text("space.txt", "alpha  beta\ngamma \n");
    allow_start_folder(&rig, &repo.root).await;
    let default_response = request_file(rig.port, &session, &repo.root, "space.txt");
    let default_payload = assert_reply(&default_response);
    assert_change(&default_payload, "space.txt", "changed", 2, 2);
    assert!(
        default_payload["patch"]
            .as_str()
            .expect("patch")
            .contains("+alpha  beta")
    );
    let ignored = diff_request(
        rig.port,
        &session,
        json!({
            "folder": repo.folder_text(),
            "file_path": "space.txt",
            "ignore_white_space": true,
        }),
    );
    let payload = assert_reply(&ignored);
    assert_no_change(&payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_e2_folder_outside_allowed_fails_before_git() {
    let (rig, session) = start_rig("file-diff-e2", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    let outside = TestRepo::new(&rig, "outside");
    outside.write_text("note.txt", "one\n");
    outside.commit("initial");
    allow_start_folder(&rig, &repo.root).await;
    let response = request_file(rig.port, &session, &outside.root, "note.txt");
    assert_error(&response, "folder-not-allowed");
    let missing_outside = rig.home.path.join("outside-missing");
    let response = request_file(rig.port, &session, &missing_outside, "note.txt");
    assert_error(&response, "folder-not-allowed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_e1_plain_and_missing_folder_return_no_change() {
    let (rig, session) = start_rig("file-diff-e1", FILES_SCOPE).await;
    let plain = rig.home.path.join("plain");
    fs::create_dir_all(plain.join("sub")).expect("create plain folder");
    allow_start_folder(&rig, &plain).await;
    let payload = assert_reply(&request_file(rig.port, &session, &plain, "note.txt"));
    assert_no_change(&payload);
    let missing = plain.join("missing");
    let payload = assert_reply(&request_file(rig.port, &session, &missing, "note.txt"));
    assert_no_change(&payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a8_e3_e6_e7_unchanged_ignored_and_rename_without_previous() {
    let (rig, session) = start_rig("file-diff-a8", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("unchanged.txt", "same\n");
    repo.write_text(".gitignore", "ignored.txt\n");
    repo.write_text("old.txt", "moved\ncontent\n");
    repo.commit("initial");
    repo.write_text("ignored.txt", "secret\n");
    repo.git(&["mv", "old.txt", "moved.txt"]);
    allow_start_folder(&rig, &repo.root).await;
    let unchanged = assert_reply(&request_file(
        rig.port,
        &session,
        &repo.root,
        "unchanged.txt",
    ));
    assert_no_change(&unchanged);
    let absent = assert_reply(&request_file(rig.port, &session, &repo.root, "absent.txt"));
    assert_no_change(&absent);
    let ignored = assert_reply(&request_file(rig.port, &session, &repo.root, "ignored.txt"));
    assert_no_change(&ignored);
    let renamed = assert_reply(&request_file(rig.port, &session, &repo.root, "moved.txt"));
    assert_change(&renamed, "moved.txt", "added", 2, 0);
    assert_eq!(renamed["file_change"]["previous_path"], Value::Null);
    assert!(
        !renamed["patch"]
            .as_str()
            .expect("patch")
            .contains("rename from")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b40_b41_literal_pathspec_route() {
    let (rig, session) = start_rig("file-diff-b40", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("b[1].txt", "one\n");
    repo.write_text("b1.txt", "other\n");
    repo.commit("initial");
    repo.write_text("b[1].txt", "one changed\n");
    repo.write_text("b1.txt", "other changed\n");
    allow_start_folder(&rig, &repo.root).await;
    let payload = assert_reply(&request_file(rig.port, &session, &repo.root, "b[1].txt"));
    assert_change(&payload, "b[1].txt", "changed", 1, 1);
    let patch = payload["patch"].as_str().expect("patch");
    assert_eq!(patch.matches("diff --git ").count(), 1);
    assert!(patch.contains("a/b[1].txt"));
    assert!(!patch.contains("a/b1.txt"));
    assert!(!patch.contains("b/b1.txt"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_absolute_path_in_subfolder_and_deleted_file() {
    let (rig, session) = start_rig("file-diff-b48", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("root.txt", "root\n");
    repo.write_text("sub/inside.txt", "inside\n");
    repo.write_text("gone.txt", "gone\nline\n");
    repo.commit("initial");
    repo.write_text("root.txt", "root changed\n");
    repo.write_text("sub/inside.txt", "inside changed\n");
    fs::remove_file(repo.root.join("gone.txt")).expect("remove file");
    let workspace = repo.root.join("sub");
    allow_start_folder(&rig, &workspace).await;
    let root_target = repo.root.join("root.txt");
    let payload = assert_reply(&request_absolute(
        rig.port,
        &session,
        &workspace,
        &root_target,
    ));
    assert_change(&payload, "root.txt", "changed", 1, 1);
    let inside_target = workspace.join("inside.txt");
    let payload = assert_reply(&request_absolute(
        rig.port,
        &session,
        &workspace,
        &inside_target,
    ));
    assert_change(&payload, "sub/inside.txt", "changed", 1, 1);
    let gone_target = repo.root.join("gone.txt");
    let payload = assert_reply(&request_absolute(
        rig.port,
        &session,
        &workspace,
        &gone_target,
    ));
    assert_change(&payload, "gone.txt", "deleted", 0, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_e14_absolute_path_outside_repository_fails() {
    let (rig, session) = start_rig("file-diff-e14", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let outside = rig.home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    allow_start_folder(&rig, &repo.root).await;
    let response = request_absolute(rig.port, &session, &repo.root, &outside);
    assert_error(&response, "path-outside-repository");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_linked_workspace_root_gives_same_diff() {
    let (rig, session) = start_rig("file-diff-link", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let link = rig.home.path.join("repo-link");
    let _guard = FolderLink::create(&repo.root, &link);
    allow_start_folder(&rig, &link).await;
    let via_link = assert_reply(&request_absolute(
        rig.port,
        &session,
        &link,
        &link.join("note.txt"),
    ));
    let real = assert_reply(&request_absolute(
        rig.port,
        &session,
        &link,
        &repo.root.join("note.txt"),
    ));
    assert_eq!(via_link, real);
    assert_change(&via_link, "note.txt", "changed", 1, 1);
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_windows_uppercase_absolute_path_gives_diff() {
    let (rig, session) = start_rig("file-diff-upper", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    allow_start_folder(&rig, &repo.root).await;
    let target = repo.root.join("note.txt");
    let upper = path_text(&target).to_uppercase();
    let response = request_file(rig.port, &session, &repo.root, &upper);
    let payload = assert_reply(&response);
    assert_change(&payload, "note.txt", "changed", 1, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e10_b48_missing_git_returns_no_change_for_absolute_path() {
    let root = TempHome::new("file-diff-missing-git");
    let repo = TestRepo::at(root.path.join("repo"));
    repo.write_text("edit.txt", "one\n");
    repo.commit("initial");
    repo.write_text("edit.txt", "two\n");
    let empty_bin = TempHome::new("file-diff-no-bin");
    let empty_text = path_text(&empty_bin.path);
    let server = RealServer::start(
        "file-diff-missing-git",
        &repo.root,
        &[("PATH", &empty_text)],
    );
    let relative = request_file(server.port, &server.session, &repo.root, "edit.txt");
    assert_no_change(&assert_reply(&relative));
    let absolute = request_absolute(
        server.port,
        &server.session,
        &repo.root,
        &repo.root.join("edit.txt"),
    );
    assert_no_change(&assert_reply(&absolute));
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_e14_absolute_path_parent_part_leaves_repository_fails() {
    let (rig, session) = start_rig("file-diff-parent", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    let outside = rig.home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    allow_start_folder(&rig, &repo.root).await;
    let target = repo.root.join("..").join("outside.txt");
    let response = request_absolute(rig.port, &session, &repo.root, &target);
    assert_error(&response, "path-outside-repository");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b40_e14_relative_path_parent_part_leaves_repository_fails() {
    let (rig, session) = start_rig("file-diff-relative-parent", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    allow_start_folder(&rig, &repo.root).await;
    let response = request_file(rig.port, &session, &repo.root, "../outside.txt");
    assert_error(&response, "path-outside-repository");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_e14_absolute_path_through_link_outside_repository_fails() {
    let (rig, session) = start_rig("file-diff-link-outside", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    let outside = rig.home.path.join("outside-dir");
    fs::create_dir_all(&outside).expect("create outside folder");
    fs::write(outside.join("secret.txt"), "secret\n").expect("write secret file");
    let link = repo.root.join("linked-outside");
    let _guard = FolderLink::create(&outside, &link);
    allow_start_folder(&rig, &repo.root).await;
    let target = link.join("secret.txt");
    let response = request_absolute(rig.port, &session, &repo.root, &target);
    assert_error(&response, "path-outside-repository");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_b14_b15_b29_e12_link_folder_outside_fails_folder_not_allowed() {
    let (rig, session) = start_rig("file-diff-a13", FILES_SCOPE).await;
    let project = rig.home.path.join("project");
    fs::create_dir_all(&project).expect("create project folder");
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    fs::write(outside.join("secret.txt"), "secret\n").expect("write secret file");
    let link = project.join("linked-outside");
    let _guard = FolderLink::create(&outside, &link);
    allow_start_folder(&rig, &project).await;
    let response = request_file(rig.port, &session, &link, "secret.txt");
    assert_error(&response, "folder-not-allowed");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_e14_windows_verbatim_prefix_path_is_checked() {
    let (rig, session) = start_rig("file-diff-verbatim", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let outside = rig.home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    allow_start_folder(&rig, &repo.root).await;
    let inside = format!(r"\\?\{}", path_text(&repo.root.join("note.txt")));
    let payload = assert_reply(&request_file(rig.port, &session, &repo.root, &inside));
    assert_change(&payload, "note.txt", "changed", 1, 1);
    let outside_text = format!(r"\\?\{}", path_text(&outside));
    let response = request_file(rig.port, &session, &repo.root, &outside_text);
    assert_error(&response, "path-outside-repository");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_b63_e14_windows_slash_drive_form_is_checked() {
    let (rig, session) = start_rig("file-diff-slash-drive", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let outside = rig.home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    allow_start_folder(&rig, &repo.root).await;
    let inside = slash_drive_form(&repo.root.join("note.txt")).expect("slash drive form");
    let payload = assert_reply(&request_file(rig.port, &session, &repo.root, &inside));
    assert_change(&payload, "note.txt", "changed", 1, 1);
    let outside_form = slash_drive_form(&outside).expect("outside slash drive form");
    let response = request_file(rig.port, &session, &repo.root, &outside_form);
    assert_error(&response, "path-outside-repository");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_b63_e14_windows_no_drive_form_is_checked() {
    let (rig, session) = start_rig("file-diff-no-drive", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    let outside = rig.home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    allow_start_folder(&rig, &repo.root).await;
    let full = path_text(&repo.root.join("note.txt"));
    let (_, rest) = full.split_once(':').expect("drive prefix");
    let slash_form = format!(
        "/{}",
        rest.trim_start_matches(['\\', '/']).replace('\\', "/")
    );
    let payload = assert_reply(&request_file(rig.port, &session, &repo.root, &slash_form));
    assert_change(&payload, "note.txt", "changed", 1, 1);
    let backslash_payload = assert_reply(&request_file(rig.port, &session, &repo.root, rest));
    assert_change(&backslash_payload, "note.txt", "changed", 1, 1);
    let outside_full = path_text(&outside);
    let (_, outside_rest) = outside_full.split_once(':').expect("outside drive prefix");
    let response = request_file(rig.port, &session, &repo.root, outside_rest);
    assert_error(&response, "path-outside-repository");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a19_b48_e14_windows_drive_relative_form_fails() {
    let (rig, session) = start_rig("file-diff-drive-relative", FILES_SCOPE).await;
    let repo = TestRepo::new(&rig, "repo");
    repo.write_text("note.txt", "one\n");
    repo.commit("initial");
    repo.write_text("note.txt", "two\n");
    allow_start_folder(&rig, &repo.root).await;
    let drive = repo.folder_text().chars().next().expect("drive letter");
    let drive_relative = format!("{drive}:secret/file.txt");
    let response = request_file(rig.port, &session, &repo.root, &drive_relative);
    assert_error(&response, "path-outside-repository");
}
