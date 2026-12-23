mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    PROJECT_CREATED_EVENT, PROJECT_RECORD_KIND, PROJECT_TITLE_MAX_CHARS, ProjectRecord, Reply,
    WORKSPACE_ROOT_MAX_CHARS, read_project_record, utf16_length,
};
use raktar_messages::{Event, FromValue, from_text};
use raktar_server::command_task::{CommandHandle, CommandOutcome, CommandReply, CommandSystem};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::state_home;
use raktar_server::test_actions::{TestActionExecutor, test_queue_kinds};
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::{EventFilter, Store};

const FIXED_TIME: &str = "2027-01-15T08:00:00Z";
const INVALID_REQUEST_TAG: &str = "invalid-request";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        Ok(ServerTime {
            unix_seconds: 1_800_000_000,
            unix_millis: 1_800_000_000_000,
            timestamp: FIXED_TIME.to_string(),
        })
    }
}

fn start_system(home: &TempHome) -> CommandSystem {
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let config = FollowUpConfig {
        clock: Arc::new(FixedClock),
        executor: Arc::new(TestActionExecutor),
        kinds: test_queue_kinds(),
        owner_id: "project-test".to_string(),
    };
    CommandSystem::start_with_follow_up(store, identity, config).expect("start command system")
}

async fn create_project(
    handle: &CommandHandle,
    command_id: &str,
    project_id: &str,
    title: &str,
    workspace_root: &str,
    create_folder: bool,
) -> CommandReply {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project(command_id, project_id, title, workspace_root, create_folder),
    )
    .await
    .expect("command timeout")
    .expect("command result")
}

fn accepted_project(reply: &CommandReply) -> ProjectRecord {
    match &reply.outcome {
        CommandOutcome::Accepted { reply, .. } => match reply.as_ref() {
            Reply::ProjectCreated { project } => project.clone(),
            other => panic!("expected project reply, got {other:?}"),
        },
        other => panic!("expected project reply, got {other:?}"),
    }
}

fn rejected_reply(reply: &CommandReply) -> (String, String, i64) {
    match &reply.outcome {
        CommandOutcome::Rejected { rejection, cursor } => {
            (rejection.tag.clone(), rejection.message.clone(), *cursor)
        }
        other => panic!("expected rejection, got {other:?}"),
    }
}

fn stored_events(home: &TempHome) -> Vec<Event> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_events(&EventFilter::default())
        .expect("read events")
        .into_iter()
        .map(|row| from_text(&row.payload).expect("decode event"))
        .collect()
}

fn project_rows(home: &TempHome) -> Vec<(String, ProjectRecord)> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_model_rows(PROJECT_RECORD_KIND)
        .expect("read model rows")
        .into_iter()
        .map(|row| {
            let record = read_project_record(&row.record_text).expect("decode project record");
            (row.key, record)
        })
        .collect()
}

fn existing_folder(home: &TempHome, name: &str) -> PathBuf {
    let folder = home.path.join(name);
    fs::create_dir_all(&folder).expect("create test folder");
    folder
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn user_home() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .expect("USERPROFILE")
    } else {
        std::env::var_os("HOME").map(PathBuf::from).expect("HOME")
    }
}

fn relative_path(from: &Path, to: &Path) -> PathBuf {
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_parts
        .iter()
        .zip(to_parts.iter())
        .take_while(|(left, right)| left == right)
        .count();
    assert!(common > 0, "test needs one root prefix");
    let mut relative = PathBuf::new();
    for _ in common..from_parts.len() {
        relative.push("..");
    }
    for part in &to_parts[common..] {
        relative.push(part.as_os_str());
    }
    relative
}

fn pad_path_to_utf16_len(path: &Path, target_len: usize) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    let mut text = path_text(path);
    let mut remaining = target_len
        .checked_sub(utf16_length(&text))
        .expect("target length covers path");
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

#[tokio::test]
async fn a1_project_create_saves_active_record_and_catalog_row() {
    let home = TempHome::new("project-a1");
    let folder = existing_folder(&home, "work");
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-create",
        "project-1",
        "  Work Folder  ",
        &path_text(&folder),
        false,
    )
    .await;
    assert!(!reply.repeat);
    let cursor = match &reply.outcome {
        CommandOutcome::Accepted { cursor, .. } => *cursor,
        other => panic!("expected accepted reply, got {other:?}"),
    };
    assert_eq!(cursor, 1);
    let project = accepted_project(&reply);
    assert_eq!(project.project_id, "project-1");
    assert_eq!(project.title, "Work Folder");
    assert_eq!(project.workspace_root, path_text(&folder));
    assert_eq!(project.created_at, FIXED_TIME);
    assert_eq!(project.updated_at, FIXED_TIME);
    assert_eq!(project.deleted_at, None);
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let rows = store
        .read_events(&EventFilter::default())
        .expect("read stored events");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seq, 1);
    let events = stored_events(&home);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_sequence, 0);
    assert_eq!(events[0].command_id.as_deref(), Some("cmd-create"));
    assert_eq!(events[0].stream, "project:project-1");
    assert_eq!(events[0].stream_position, 1);
    assert_eq!(events[0].event_type, PROJECT_CREATED_EVENT);
    assert_eq!(events[0].occurred_at, FIXED_TIME);
    assert_eq!(
        ProjectRecord::from_value(events[0].payload.clone()).expect("project payload"),
        project
    );
    let rows = project_rows(&home);
    assert_eq!(rows, vec![("project-1".to_string(), project.clone())]);
    let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
        .await
        .expect("state timeout")
        .expect("state result");
    assert_eq!(state.project("project-1"), Some(&project));
    assert_eq!(state.projects().len(), 1);
    assert_eq!(state.environment_stream_position(), 0);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn b33_repeat_project_command_returns_stored_reply_without_new_events() {
    let home = TempHome::new("project-repeat");
    let folder = existing_folder(&home, "work");
    let mut system = start_system(&home);
    let handle = system.handle();
    let root = path_text(&folder);
    let first = create_project(&handle, "cmd-1", "project-1", "Work", &root, false).await;
    let second = create_project(&handle, "cmd-1", "project-1", "Work", &root, false).await;
    assert!(!first.repeat);
    assert!(second.repeat);
    assert_eq!(first.outcome, second.outcome);
    assert_eq!(stored_events(&home).len(), 1);
    assert_eq!(project_rows(&home).len(), 1);
    let rejection = create_project(&handle, "cmd-bad", "project-bad", "   ", &root, false).await;
    let (tag, _, _) = rejected_reply(&rejection);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    let repeated = create_project(&handle, "cmd-bad", "project-bad", "   ", &root, false).await;
    assert!(repeated.repeat);
    assert_eq!(rejection.outcome, repeated.outcome);
    assert_eq!(stored_events(&home).len(), 1);
    assert_eq!(project_rows(&home).len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a2_paths_normalize_home_marker_trailing_separators_dot_segments_and_relative() {
    let home = TempHome::new("project-a2");
    let child = existing_folder(&home, "child");
    let cwd = std::env::current_dir().expect("current folder");
    let relative_child = cwd.join("tests");
    assert!(
        relative_child.is_dir(),
        "test needs a folder on the same drive as the working folder"
    );
    let relative = relative_path(&cwd, &relative_child);
    let separator = std::path::MAIN_SEPARATOR;
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(&handle, "cmd-home", "p-home", "Home", "~", false).await;
    let project = accepted_project(&reply);
    assert_eq!(project.workspace_root, path_text(&user_home()));
    let child_raw = format!("{}{separator}.{separator}", path_text(&child));
    let reply = create_project(&handle, "cmd-child", "p-child", "Child", &child_raw, false).await;
    let project = accepted_project(&reply);
    assert_eq!(project.workspace_root, path_text(&child));
    assert!(Path::new(&project.workspace_root).is_absolute());
    let relative_raw = format!("{}{separator}.{separator}", relative.display());
    let reply = create_project(
        &handle,
        "cmd-rel",
        "p-rel",
        "Relative",
        &relative_raw,
        false,
    )
    .await;
    let project = accepted_project(&reply);
    assert_eq!(project.workspace_root, path_text(&relative_child));
    assert!(Path::new(&project.workspace_root).is_absolute());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a5_missing_folder_is_created_with_create_folder_flag() {
    let home = TempHome::new("project-a5");
    let missing = home.path.join("new-folder");
    assert!(!missing.exists());
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-create",
        "p-new",
        "New",
        &path_text(&missing),
        true,
    )
    .await;
    let project = accepted_project(&reply);
    assert!(missing.is_dir());
    assert_eq!(project.workspace_root, path_text(&missing));
    assert_eq!(project_rows(&home).len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e5_missing_folder_without_create_flag_is_refused() {
    let home = TempHome::new("project-e5");
    let missing = home.path.join("missing");
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-e5",
        "p-e5",
        "Missing",
        &path_text(&missing),
        false,
    )
    .await;
    let (tag, _, cursor) = rejected_reply(&reply);
    assert_eq!(tag, "project-folder-missing");
    assert_eq!(cursor, 0);
    assert!(!missing.exists());
    assert!(stored_events(&home).is_empty());
    assert!(project_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e6_file_path_is_refused() {
    let home = TempHome::new("project-e6");
    let file = home.path.join("file.txt");
    fs::write(&file, "not a folder").expect("write file");
    let mut system = start_system(&home);
    let handle = system.handle();
    for (command_id, create_folder) in [("cmd-e6-no", false), ("cmd-e6-yes", true)] {
        let reply = create_project(
            &handle,
            command_id,
            "p-e6",
            "File",
            &path_text(&file),
            create_folder,
        )
        .await;
        let (tag, _, _) = rejected_reply(&reply);
        assert_eq!(tag, "project-folder-not-directory");
    }
    assert!(file.is_file());
    assert!(stored_events(&home).is_empty());
    assert!(project_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e7_uncreatable_folder_is_refused() {
    let home = TempHome::new("project-e7");
    let file = home.path.join("blocker");
    fs::write(&file, "blocker file").expect("write blocker");
    let uncreatable = file.join("child");
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-e7",
        "p-e7",
        "Uncreatable",
        &path_text(&uncreatable),
        true,
    )
    .await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, "project-folder-create-failed");
    assert!(!uncreatable.exists());
    assert!(stored_events(&home).is_empty());
    assert!(project_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e8_duplicate_active_project_root_is_refused() {
    let home = TempHome::new("project-e8");
    let folder = existing_folder(&home, "work");
    let root = path_text(&folder);
    let mut system = start_system(&home);
    let handle = system.handle();
    let first = create_project(&handle, "cmd-1", "p-1", "One", &root, false).await;
    assert!(matches!(first.outcome, CommandOutcome::Accepted { .. }));
    let reply = create_project(&handle, "cmd-2", "p-2", "Two", &root, false).await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, "project-workspace-root-taken");
    assert_eq!(stored_events(&home).len(), 1);
    assert_eq!(project_rows(&home).len(), 1);
    let state = tokio::time::timeout(WAIT_TIMEOUT, handle.decision_state())
        .await
        .expect("state timeout")
        .expect("state result");
    assert_eq!(state.projects().len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[cfg(windows)]
#[tokio::test]
async fn a6_windows_root_variant_ignores_case_and_separator() {
    let home = TempHome::new("project-a6-windows");
    let folder = existing_folder(&home, "WorkDir");
    let root = path_text(&folder);
    let variant = root.replace('\\', "/").to_uppercase();
    let mut system = start_system(&home);
    let handle = system.handle();
    let first = create_project(&handle, "cmd-1", "p-1", "One", &root, false).await;
    assert!(matches!(first.outcome, CommandOutcome::Accepted { .. }));
    let reply = create_project(&handle, "cmd-2", "p-2", "Two", &variant, false).await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, "project-workspace-root-taken");
    assert_eq!(project_rows(&home).len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[cfg(windows)]
#[tokio::test]
async fn e9_wsl_share_path_is_refused() {
    let home = TempHome::new("project-e9");
    let mut system = start_system(&home);
    let handle = system.handle();
    for (command_id, project_id, root) in [
        ("cmd-e9-a", "p-e9-a", r"\\wsl$\Ubuntu\home\person\work"),
        (
            "cmd-e9-b",
            "p-e9-b",
            r"\\wsl.localhost\Ubuntu\home\person\work",
        ),
    ] {
        let reply = create_project(&handle, command_id, project_id, "WSL", root, false).await;
        let (tag, message, _) = rejected_reply(&reply);
        assert_eq!(tag, "project-wsl-share");
        assert!(message.contains("WSL environment"), "message: {message}");
    }
    assert!(stored_events(&home).is_empty());
    assert!(project_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn e10_worktree_metadata_folder_is_refused() {
    let home = TempHome::new("project-e10");
    let metadata = home
        .path
        .join("main")
        .join(".git")
        .join("worktrees")
        .join("wt1");
    fs::create_dir_all(&metadata).expect("create metadata folder");
    fs::write(metadata.join("HEAD"), "ref: refs/heads/main").expect("write HEAD");
    fs::write(metadata.join("commondir"), "../..").expect("write commondir");
    fs::write(metadata.join("gitdir"), "C:/work/wt1/.git").expect("write gitdir");
    fs::write(metadata.join("index"), "index").expect("write index");
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-e10",
        "p-e10",
        "Metadata",
        &path_text(&metadata),
        false,
    )
    .await;
    let (tag, message, _) = rejected_reply(&reply);
    assert_eq!(tag, "project-worktree-metadata");
    assert!(message.contains("worktree folder"), "message: {message}");
    assert!(stored_events(&home).is_empty());
    assert!(project_rows(&home).is_empty());
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a6_checkout_folder_is_accepted() {
    let home = TempHome::new("project-a6-checkout");
    let checkout = existing_folder(&home, "checkout");
    fs::create_dir(checkout.join(".git")).expect("create .git folder");
    fs::write(checkout.join("HEAD"), "ref: refs/heads/main").expect("write HEAD");
    fs::write(checkout.join("commondir"), "../..").expect("write commondir");
    fs::write(checkout.join("gitdir"), "C:/work/wt1/.git").expect("write gitdir");
    let mut system = start_system(&home);
    let handle = system.handle();
    let reply = create_project(
        &handle,
        "cmd-checkout",
        "p-checkout",
        "Checkout",
        &path_text(&checkout),
        false,
    )
    .await;
    let project = accepted_project(&reply);
    assert_eq!(project.workspace_root, path_text(&checkout));
    assert_eq!(project_rows(&home).len(), 1);
    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn a16_project_title_workspace_root_and_id_limits_are_enforced() {
    let home = TempHome::new("project-a16");
    let mut system = start_system(&home);
    let handle = system.handle();
    let title_at_limit = "a".repeat(PROJECT_TITLE_MAX_CHARS);
    let title_folder = existing_folder(&home, "title-ok");
    let reply = create_project(
        &handle,
        "cmd-title-ok",
        "p-title-ok",
        &title_at_limit,
        &path_text(&title_folder),
        false,
    )
    .await;
    let project = accepted_project(&reply);
    assert_eq!(project.title, title_at_limit);

    let title_over_folder = home.path.join("title-over-folder");
    let title_over = "a".repeat(PROJECT_TITLE_MAX_CHARS + 1);
    let reply = create_project(
        &handle,
        "cmd-title-over",
        "p-title-over",
        &title_over,
        &path_text(&title_over_folder),
        true,
    )
    .await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    assert!(!title_over_folder.exists());

    let root_at_folder = home.path.join("root-at-limit");
    let root_at = pad_path_to_utf16_len(&root_at_folder, WORKSPACE_ROOT_MAX_CHARS);
    let reply = create_project(
        &handle,
        "cmd-root-at",
        "p-root-at",
        "Root At Limit",
        &root_at,
        true,
    )
    .await;
    let project = accepted_project(&reply);
    assert_eq!(project.workspace_root, path_text(&root_at_folder));
    assert!(root_at_folder.is_dir());

    let root_over_folder = home.path.join("root-over-limit");
    let root_over = pad_path_to_utf16_len(&root_over_folder, WORKSPACE_ROOT_MAX_CHARS + 1);
    let reply = create_project(
        &handle,
        "cmd-root-over",
        "p-root-over",
        "Root Over Limit",
        &root_over,
        true,
    )
    .await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    assert!(!root_over_folder.exists());

    let id_folder = existing_folder(&home, "id-ok");
    let id_at_limit = "i".repeat(256);
    let reply = create_project(
        &handle,
        &id_at_limit,
        &"p".repeat(256),
        "Ids",
        &path_text(&id_folder),
        false,
    )
    .await;
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    let reply = create_project(
        &handle,
        &"c".repeat(257),
        "p-command-over",
        "Ids",
        &path_text(&id_folder),
        false,
    )
    .await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    let reply = create_project(
        &handle,
        "cmd-project-over",
        &"p".repeat(257),
        "Ids",
        &path_text(&id_folder),
        false,
    )
    .await;
    let (tag, _, _) = rejected_reply(&reply);
    assert_eq!(tag, INVALID_REQUEST_TAG);
    assert_eq!(project_rows(&home).len(), 3);
    drop(handle);
    system.shutdown().await;
}
