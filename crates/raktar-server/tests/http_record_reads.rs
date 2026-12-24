mod common;
mod engine_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::http::{Response, envelope, request};
use engine_support::{BASE_SECONDS, assert_error, rig_session, seed_provider, spawn_rig};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_wire::{PROVIDER_RECORD_READ, REPOSITORY_STATE_READ};
use serde_json::{Value, json};

const PROVIDER_RECORDS_PATH: &str = "/v1/providers/records";
const REPOSITORY_STATE_PATH: &str = "/v1/git/repository-state";
const STATE_READ_SCOPE: &str = "state-read";
const STATE_OPERATE_SCOPE: &str = "state-operate";
const ID_LIMIT: usize = 256;
const OVER_LIMIT: usize = 257;
const SESSION_EXPIRY: i64 = BASE_SECONDS + 1_000;

struct GitRepo {
    root: PathBuf,
}

impl GitRepo {
    fn new(parent: &Path, name: &str) -> Self {
        let root = parent.join(name);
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

    fn write_text(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, text).expect("write file");
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn folder_text(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }
}

fn post_read(
    port: u16,
    path: &str,
    session: &str,
    id: Option<&str>,
    name: &str,
    payload: Value,
) -> Response {
    let body = envelope("command", id, name, payload);
    let auth = format!("Bearer {session}");
    request(
        port,
        "POST",
        path,
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        Some(&body),
    )
}

fn assert_scope_denied(response: &Response, expected_scope: &str, expected_name: &str) -> Value {
    let envelope = assert_error(response, 403, "scope-denied");
    assert_eq!(envelope["name"], expected_name);
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        expected_scope
    );
    envelope
}

fn assert_reply(response: &Response, expected_id: Option<&str>, expected_name: &str) -> Value {
    assert_eq!(
        response.status,
        200,
        "{expected_name} failed: {}",
        String::from_utf8_lossy(&response.body)
    );
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["name"], expected_name);
    match expected_id {
        Some(id) => assert_eq!(envelope["id"], id),
        None => assert!(envelope["id"].is_null()),
    }
    envelope["payload"].clone()
}

fn assert_bad_id_and_wrong_name(port: u16, path: &str, session: &str, payload: Value) {
    let over_id = "a".repeat(OVER_LIMIT);
    let too_long = post_read(
        port,
        path,
        session,
        Some(&over_id),
        PROVIDER_RECORD_READ,
        payload.clone(),
    );
    assert_error(&too_long, 400, "invalid-request");

    let wrong = post_read(
        port,
        path,
        session,
        Some("req-wrong"),
        "other-read",
        payload,
    );
    assert_error(&wrong, 400, "invalid-request");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a21_a22_b49_b51_b211_provider_record_read_checks_state_read_scope_and_ids() {
    let rig = spawn_rig("engine-provider-read").await;
    seed_provider(rig.system.handle()).await;

    rig.state
        .install_test_session("operate-only", &[STATE_OPERATE_SCOPE], SESSION_EXPIRY)
        .await;
    let denied = post_read(
        rig.port,
        PROVIDER_RECORDS_PATH,
        "operate-only",
        Some("req-denied"),
        PROVIDER_RECORD_READ,
        json!({}),
    );
    let denied_envelope = assert_scope_denied(&denied, STATE_READ_SCOPE, PROVIDER_RECORD_READ);
    assert!(denied_envelope["payload"].get("provider_records").is_none());

    rig.state
        .install_test_session("read-only", &[STATE_READ_SCOPE], SESSION_EXPIRY)
        .await;
    assert_bad_id_and_wrong_name(rig.port, PROVIDER_RECORDS_PATH, "read-only", json!({}));

    let limit_id = "p".repeat(ID_LIMIT);
    let ok = post_read(
        rig.port,
        PROVIDER_RECORDS_PATH,
        "read-only",
        Some(&limit_id),
        PROVIDER_RECORD_READ,
        json!({}),
    );
    let payload = assert_reply(&ok, Some(&limit_id), PROVIDER_RECORD_READ);
    let records = payload["provider_records"]
        .as_array()
        .expect("provider_records array");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(records[0]["status"], "ready");
    assert_eq!(records[0]["found"], true);
    rig.shutdown().await;
}

fn assert_branch_and_detached_state(port: u16, session: &str, repo: &GitRepo) {
    let branch_before = repo.git(&["symbolic-ref", "--short", "HEAD"]);
    let head_before = repo.git(&["rev-parse", "HEAD"]);
    let staged_before = repo.git(&["diff", "--cached"]);
    let response = post_read(
        port,
        REPOSITORY_STATE_PATH,
        session,
        Some("req-branch"),
        REPOSITORY_STATE_READ,
        json!({"folder": repo.folder_text()}),
    );
    let payload = assert_reply(&response, Some("req-branch"), REPOSITORY_STATE_READ);
    assert_eq!(payload["is_repository"], true);
    assert!(payload["repository_root"].as_str().is_some());
    assert_eq!(payload["branch_name"], branch_before.trim());
    assert_eq!(payload["has_working_tree_changes"], true);
    assert_eq!(payload["changed_files"].as_array().map(Vec::len), Some(1));
    assert_eq!(payload["changed_files"][0]["path"], "note.txt");
    assert_eq!(payload["added_lines"], 1);
    assert_eq!(payload["removed_lines"], 0);
    assert_eq!(
        repo.git(&["symbolic-ref", "--short", "HEAD"]),
        branch_before
    );
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head_before);
    assert_eq!(repo.git(&["diff", "--cached"]), staged_before);

    repo.git(&["checkout", "-q", "--detach", "HEAD"]);
    let detached = post_read(
        port,
        REPOSITORY_STATE_PATH,
        session,
        Some("req-detached"),
        REPOSITORY_STATE_READ,
        json!({"folder": repo.folder_text()}),
    );
    let detached_payload = assert_reply(&detached, Some("req-detached"), REPOSITORY_STATE_READ);
    assert_eq!(detached_payload["is_repository"], true);
    assert!(detached_payload["branch_name"].is_null());
}

fn assert_missing_and_locked_repo_state(port: u16, session: &str, home: &Path, repo: &GitRepo) {
    let missing_folder = home.join("does-not-exist");
    let missing = post_read(
        port,
        REPOSITORY_STATE_PATH,
        session,
        Some("req-missing"),
        REPOSITORY_STATE_READ,
        json!({"folder": missing_folder.to_string_lossy()}),
    );
    let missing_payload = assert_reply(&missing, Some("req-missing"), REPOSITORY_STATE_READ);
    assert_eq!(missing_payload["is_repository"], false);
    assert!(missing_payload["branch_name"].is_null());
    assert_eq!(missing_payload["has_working_tree_changes"], false);
    assert_eq!(missing_payload["changed_files"], json!([]));
    assert_eq!(missing_payload["added_lines"], 0);
    assert_eq!(missing_payload["removed_lines"], 0);

    let lock_path = repo.root.join(".git").join("index.lock");
    fs::write(&lock_path, "locked").expect("write index lock");
    let locked = post_read(
        port,
        REPOSITORY_STATE_PATH,
        session,
        Some("req-locked"),
        REPOSITORY_STATE_READ,
        json!({"folder": repo.folder_text()}),
    );
    let locked_envelope = assert_error(&locked, 409, "conflict");
    assert_eq!(
        locked_envelope["payload"]["details"]["reason"],
        "index-locked"
    );
    fs::remove_file(lock_path).expect("remove index lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a1_a7_a10_b1_b2_b3_b16_b211_e1_e8_repository_state_read_route() {
    let rig = spawn_rig("engine-repo-state-read").await;
    let repo = GitRepo::new(&rig.home.path, "repo");
    repo.write_text("note.txt", "line one\n");
    repo.commit("init");
    repo.write_text("note.txt", "line one\nline two\n");

    rig.state
        .install_test_session("operate-only", &[STATE_OPERATE_SCOPE], SESSION_EXPIRY)
        .await;
    let denied = post_read(
        rig.port,
        REPOSITORY_STATE_PATH,
        "operate-only",
        Some("req-denied"),
        REPOSITORY_STATE_READ,
        json!({"folder": repo.folder_text()}),
    );
    assert_scope_denied(&denied, STATE_READ_SCOPE, REPOSITORY_STATE_READ);

    let session = rig_session(rig.port);
    let over_id = "r".repeat(OVER_LIMIT);
    let too_long = post_read(
        rig.port,
        REPOSITORY_STATE_PATH,
        &session,
        Some(&over_id),
        REPOSITORY_STATE_READ,
        json!({"folder": repo.folder_text()}),
    );
    assert_error(&too_long, 400, "invalid-request");

    let relative = post_read(
        rig.port,
        REPOSITORY_STATE_PATH,
        &session,
        Some("req-relative"),
        REPOSITORY_STATE_READ,
        json!({"folder": "relative/path"}),
    );
    assert_error(&relative, 400, "invalid-request");

    assert_branch_and_detached_state(rig.port, &session, &repo);
    assert_missing_and_locked_repo_state(rig.port, &session, &rig.home.path, &repo);
    rig.shutdown().await;
}
