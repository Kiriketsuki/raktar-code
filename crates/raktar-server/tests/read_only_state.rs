mod common;

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::time::SystemTime;

use common::{TempHome, WAIT_TIMEOUT, free_loopback_port, parse_logs, spawn_exit, spawn_ready};
use raktar_core::DISPLAY_NAME_SET_EVENT;
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::error::EXIT_STARTUP_FAILURE;
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};

const SEEDED_STREAM: &str = "environment";
const SEEDED_COMMAND_ID: &str = "cmd-a20-seed";
const SEEDED_EVENT_ID: &str = "event-a20-seed";
const SEEDED_DISPLAY_NAME: &str = "A20 State";
const EXPECTED_STREAM_POSITION: i64 = 1;
const WRITE_ACCESS_TAG: &str = "state-not-writable";
const WRITABLE_TEXT: &str = "writable";
const REMOVE_TEXT: &str = "remove";

fn seed_state(home: &Path) -> String {
    let identity =
        raktar_server::identity::load_or_create_environment_identity(home).expect("seed identity");
    let payload = Value::Record(vec![(
        "display_name".to_string(),
        Value::Text(SEEDED_DISPLAY_NAME.to_string()),
    )]);
    let stream_position = u64::try_from(EXPECTED_STREAM_POSITION).expect("stream position");
    let event = Event {
        event_sequence: stream_position,
        event_id: SEEDED_EVENT_ID.to_string(),
        command_id: Some(SEEDED_COMMAND_ID.to_string()),
        stream: SEEDED_STREAM.to_string(),
        stream_position,
        event_type: DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: "2026-12-22T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload,
    };
    let payload_text = to_text(&event).expect("encode seed event");
    let schema_version = i64::try_from(VALUE_VERSION).expect("payload version");
    let request = CommitRequest {
        command_id: SEEDED_COMMAND_ID.to_string(),
        target_kind: TargetKind::Thread,
        target: "seed-thread".to_string(),
        target_stream: SEEDED_STREAM.to_string(),
        command_name: DISPLAY_NAME_SET_EVENT.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: Some("seeded".to_string()),
        events: vec![NewEvent {
            event_id: SEEDED_EVENT_ID.to_string(),
            stream: SEEDED_STREAM.to_string(),
            stream_position: EXPECTED_STREAM_POSITION,
            event_type: DISPLAY_NAME_SET_EVENT.to_string(),
            occurred_at: 1,
            run_id: None,
            turn_step_id: None,
            payload: payload_text,
            schema_version,
        }],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let mut store = Store::open(state_home::database_path(home)).expect("seed store open");
    store.commit(request).expect("seed commit");
    identity
}

#[derive(Debug, PartialEq, Eq)]
struct FileSnapshot {
    name: String,
    bytes: Vec<u8>,
    modified: SystemTime,
}

fn snapshot_files(home: &Path) -> Vec<FileSnapshot> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(home).expect("read home") {
        let entry = entry.expect("home entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let metadata = fs::metadata(&path).expect("file metadata");
        entries.push(FileSnapshot {
            name: entry.file_name().to_string_lossy().into_owned(),
            bytes: fs::read(&path).expect("file bytes"),
            modified: metadata.modified().expect("file modified time"),
        });
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    entries
}

struct ReadOnlyAccess {
    path: PathBuf,
    original: fs::Permissions,
}

impl ReadOnlyAccess {
    fn take(path: &Path) -> Self {
        let original = take_write_access(path);
        Self {
            path: path.to_path_buf(),
            original,
        }
    }

    fn restore(&self) {
        fs::set_permissions(&self.path, self.original.clone()).expect("restore permissions");
    }
}

impl Drop for ReadOnlyAccess {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, self.original.clone());
    }
}

struct FolderWriteDeny {
    path: PathBuf,
    #[cfg(not(windows))]
    original: fs::Permissions,
}

impl FolderWriteDeny {
    fn take(path: &Path) -> Self {
        #[cfg(windows)]
        {
            run_icacls(path, &["/deny", "*S-1-1-0:(WD,AD)"]);
            Self {
                path: path.to_path_buf(),
            }
        }
        #[cfg(not(windows))]
        {
            let original = take_write_access(path);
            Self {
                path: path.to_path_buf(),
                original,
            }
        }
    }

    fn restore(&self) {
        #[cfg(windows)]
        {
            run_icacls(&self.path, &["/remove:d", "*S-1-1-0"]);
        }
        #[cfg(not(windows))]
        {
            fs::set_permissions(&self.path, self.original.clone()).expect("restore permissions");
        }
    }
}

impl Drop for FolderWriteDeny {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let _ = Command::new("icacls")
                .arg(&self.path)
                .args(["/remove:d", "*S-1-1-0"])
                .status();
        }
        #[cfg(not(windows))]
        {
            let _ = fs::set_permissions(&self.path, self.original.clone());
        }
    }
}

#[cfg(windows)]
fn run_icacls(path: &Path, args: &[&str]) {
    let status = Command::new("icacls")
        .arg(path)
        .args(args)
        .status()
        .expect("run icacls");
    assert!(status.success(), "icacls failed for {args:?}");
}

#[cfg(unix)]
fn take_write_access(path: &Path) -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    let original = fs::metadata(path).expect("metadata").permissions();
    let mode = original.mode() & !0o222;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set read-only access");
    original
}

#[cfg(not(unix))]
fn take_write_access(path: &Path) -> fs::Permissions {
    let original = fs::metadata(path).expect("metadata").permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(path, readonly).expect("set read-only access");
    original
}

fn assert_refused_start(home: &Path, expected: &Path) {
    assert_refused_start_names(home, &[expected]);
}

fn assert_refused_start_names(home: &Path, expected: &[&Path]) {
    let port = free_loopback_port("127.0.0.1");
    let (code, output) = spawn_exit(home, "127.0.0.1", port);
    assert_eq!(code, Some(i32::from(EXIT_STARTUP_FAILURE)));
    assert!(output.stdout.is_empty(), "unexpected readiness output");
    let logs = parse_logs(&output.stderr);
    assert!(!logs.iter().any(|log| log["event"] == "server_ready"));
    let error = logs
        .iter()
        .find(|log| log["error_tag"] == WRITE_ACCESS_TAG)
        .expect("write access error log");
    let message = error["message"].as_str().expect("error message text");
    for path in expected {
        let expected_text = path.to_string_lossy();
        assert!(
            message.contains(expected_text.as_ref()),
            "message {message:?} must name {path:?}"
        );
    }
    let lowered = message.to_lowercase();
    assert!(
        lowered.contains(WRITABLE_TEXT),
        "message {message:?} must give the fix"
    );
    assert!(
        lowered.contains("make"),
        "message {message:?} must tell the person to make it writable"
    );
    assert!(
        !lowered.contains(REMOVE_TEXT),
        "message {message:?} must not tell the person to remove a file"
    );
}

fn assert_ready_and_keeps_state(home: &Path, identity: &str) {
    let port = free_loopback_port("127.0.0.1");
    let process = spawn_ready(home, "127.0.0.1", port);
    let replay = process.wait_for_stderr_line("state_replayed", WAIT_TIMEOUT);
    let log: serde_json::Value = serde_json::from_str(&replay).expect("replay log");
    // A start check adds provider record events, so the stream position only grows.
    assert!(
        log["environment_stream_position"]
            .as_i64()
            .is_some_and(|position| position >= EXPECTED_STREAM_POSITION)
    );
    assert_eq!(common::read_identity(home), identity);
    let _ = process.finish();
}

fn remove_if_exists(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("remove {path:?}: {error}"),
    }
}

#[test]
fn e14_read_only_state_home_refuses_start_and_changes_no_file() {
    let home = TempHome::new("a20-home");
    let identity = seed_state(&home.path);
    let guard = FolderWriteDeny::take(&home.path);
    let before = snapshot_files(&home.path);
    assert_refused_start(&home.path, &home.path);
    assert_eq!(snapshot_files(&home.path), before);
    guard.restore();
    assert_ready_and_keeps_state(&home.path, &identity);
    drop(guard);
}

#[cfg(windows)]
#[test]
fn a20_windows_state_home_read_only_attribute_with_normal_access_starts() {
    let home = TempHome::new("a20-win-attr");
    let identity = seed_state(&home.path);
    let guard = ReadOnlyAccess::take(&home.path);
    assert_ready_and_keeps_state(&home.path, &identity);
    guard.restore();
    drop(guard);
}

#[test]
fn e14_read_only_database_file_refuses_start_and_creates_no_sidecar() {
    let home = TempHome::new("a20-db");
    let identity = seed_state(&home.path);
    let journal_paths = state_home::database_journal_paths(&home.path);
    for journal in journal_paths {
        remove_if_exists(&journal);
    }
    let db_path = state_home::database_path(&home.path);
    let guard = ReadOnlyAccess::take(&db_path);
    let before = snapshot_files(&home.path);
    assert_refused_start(&home.path, &db_path);
    assert_eq!(snapshot_files(&home.path), before);
    for journal in state_home::database_journal_paths(&home.path) {
        assert!(!journal.exists(), "side file appeared: {journal:?}");
    }
    guard.restore();
    assert_ready_and_keeps_state(&home.path, &identity);
    drop(guard);
}

#[test]
fn e14_read_only_journal_file_refuses_start_after_unclean_stop() {
    let home = TempHome::new("a20-journal");
    let identity = seed_state(&home.path);
    let port = free_loopback_port("127.0.0.1");
    let mut unclean = spawn_ready(&home.path, "127.0.0.1", port);
    unclean.hard_kill();
    let _ = unclean.finish();
    for journal in state_home::database_journal_paths(&home.path) {
        assert!(journal.exists(), "unclean start leaves {journal:?}");
        let guard = ReadOnlyAccess::take(&journal);
        let before = snapshot_files(&home.path);
        assert_refused_start(&home.path, &journal);
        assert_eq!(snapshot_files(&home.path), before);
        guard.restore();
    }
    assert_ready_and_keeps_state(&home.path, &identity);
}

#[test]
fn a20_writable_state_home_starts_and_keeps_state() {
    let home = TempHome::new("a20-writable");
    let identity = seed_state(&home.path);
    assert_ready_and_keeps_state(&home.path, &identity);
}

// Spec 03 A20, B41 and B43: both paths block the start and the error names both.
#[test]
fn a20_b41_b43_read_only_state_home_and_database_together_names_both() {
    let home = TempHome::new("a20-home-db");
    let identity = seed_state(&home.path);
    let db_path = state_home::database_path(&home.path);
    let home_guard = FolderWriteDeny::take(&home.path);
    let db_guard = ReadOnlyAccess::take(&db_path);
    let before = snapshot_files(&home.path);
    assert_refused_start_names(&home.path, &[&home.path, &db_path]);
    assert_eq!(snapshot_files(&home.path), before);
    db_guard.restore();
    home_guard.restore();
    assert_ready_and_keeps_state(&home.path, &identity);
    drop(db_guard);
    drop(home_guard);
}
