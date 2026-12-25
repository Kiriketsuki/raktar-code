//! Proof tests for approval paths that stop unallowed runs.

mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_core::{ChangedPaths, RequestKind, ToolKind};
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{
    ApprovalRequestRecord, ApprovalStatus, ProviderEvent, ProviderTurnStatus,
};
use serde_json::{Value, json};

const SCRIPTED_SESSION: &str = "scripted-session";
const SCRIPTED_TOOL: &str = "scripted-tool";
const UNTYPED_TOOL: &str = "untyped-tool";
const LINE_EDIT_TOOL: &str = "line-edit";
const UNTYPED_TITLE: &str = "Run custom migration";
const INSIDE_FILE: &str = "inside.txt";
const OTHER_FILE: &str = "other.txt";
#[cfg(unix)]
const SAMPLE_TEXT: &str = "text";
const REJECT_CHOICE_TEXT: &str = "Permission choice: reject-once";
const LINE_NUMBER_TEXT: &str = "12";
const GOOD_DIFF_TEXT: &str = "good";
const MISSING_PATH_TEXT: &str = "missing path";
const EDIT_TITLE: &str = "Edit";
const KIND_EDIT: &str = "edit";
const STATUS_PENDING: &str = "pending";
const UPDATE_TOOL_CALL: &str = "tool_call";
const UPDATE_TOOL_CALL_UPDATE: &str = "tool_call_update";
const ARG_TURN_SCRIPT: &str = "--turn-script";
const ARG_TURN_FULL: &str = "full";
#[cfg(unix)]
const ARG_PERMISSION_KIND: &str = "--permission-kind";
#[cfg(unix)]
const ARG_PERMISSION_LOCATIONS: &str = "--permission-locations";
#[cfg(unix)]
const ARG_PROMPT_WAIT_FOR: &str = "--prompt-wait-for";
#[cfg(unix)]
const PROMPT_GATE_FILE: &str = "a69-prompt.go";
const ARG_RAW_EARLY_UPDATE: &str = "--raw-early-update";
const ARG_RAW_PERMISSION_TOOL_CALL: &str = "--raw-permission-tool-call";
#[cfg(windows)]
const GIT_DIR: &str = ".git";
#[cfg(windows)]
const GIT_INDEX_STREAM_PATH: &str = ".git::$INDEX_ALLOCATION\\config";
#[cfg(unix)]
const FOLDER_LOCKED_MODE: u32 = 0o000;
#[cfg(unix)]
const FOLDER_OPEN_MODE: u32 = 0o755;

#[cfg(unix)]
struct FolderModeGuard {
    path: std::path::PathBuf,
    restored: bool,
}

#[cfg(unix)]
impl FolderModeGuard {
    fn lock(path: std::path::PathBuf) -> std::io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(FOLDER_LOCKED_MODE))?;
        Ok(Self {
            path,
            restored: false,
        })
    }

    fn restore(&mut self) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        if self.restored {
            return Ok(());
        }
        std::fs::set_permissions(
            &self.path,
            std::fs::Permissions::from_mode(FOLDER_OPEN_MODE),
        )?;
        self.restored = true;
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for FolderModeGuard {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("could not restore folder mode: {error}");
        }
    }
}

fn inside_path(rig: &WorkerRig, name: &str) -> String {
    rig.workspace.join(name).to_string_lossy().into_owned()
}

fn raw_early_update(update: Value) -> Value {
    json!({
        "sessionId": SCRIPTED_SESSION,
        "update": update,
    })
}

fn full_raw_args(early_updates: &[Value], tool_call: &Value) -> Vec<String> {
    let mut full_args = args(&[ARG_TURN_SCRIPT, ARG_TURN_FULL]);
    for update in early_updates {
        full_args.push(ARG_RAW_EARLY_UPDATE.to_owned());
        full_args.push(update.to_string());
    }
    full_args.push(ARG_RAW_PERMISSION_TOOL_CALL.to_owned());
    full_args.push(tool_call.to_string());
    full_args
}

async fn run_decline_case(
    rig: &WorkerRig,
    name: &str,
    agent_args: Vec<String>,
) -> ApprovalRequestRecord {
    save_agent(
        rig,
        &format!("cmd-{name}"),
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let request = turn_request(
        &format!("thread-{name}"),
        &rig.workspace,
        PermissionMode::AcceptEdits,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    let event = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval request");
    };
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id.clone(),
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let outcome =
        wait_turn_end_and_approval(&mut events, &turn_id, Some(record.request_id.as_str())).await;
    assert_eq!(outcome.status, ProviderTurnStatus::Completed);
    assert!(outcome.error.is_none());
    assert!(outcome.resolved);
    assert!(has_text(&outcome.items, REJECT_CHOICE_TEXT));
    assert!(rig.workers.snapshot().approvals.is_empty());
    record
}

#[cfg(unix)]
async fn finish_declined_turn(
    rig: &WorkerRig,
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
) -> ApprovalRequestRecord {
    let event = next_event(events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval request");
    };
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id.clone(),
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let outcome =
        wait_turn_end_and_approval(events, turn_id, Some(record.request_id.as_str())).await;
    assert_eq!(outcome.status, ProviderTurnStatus::Completed);
    assert!(outcome.error.is_none());
    assert!(outcome.resolved);
    assert!(has_text(&outcome.items, REJECT_CHOICE_TEXT));
    assert!(rig.workers.snapshot().approvals.is_empty());
    record
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A69 and B192. Ask when the project folder cannot be read.
async fn spec05_a69_10_unreadable_project_folder_asks_under_accept_edits() {
    let rig = start_rig("proof-a69-10", fast_config()).await;
    let target = rig.workspace.join(INSIDE_FILE);
    std::fs::write(&target, SAMPLE_TEXT).expect("write target file");
    let gate = rig.home.path.join(PROMPT_GATE_FILE);
    let gate_text = gate.to_string_lossy().into_owned();
    let location = target.to_string_lossy().into_owned();
    let agent_args = args(&[
        ARG_TURN_SCRIPT,
        ARG_TURN_FULL,
        ARG_PERMISSION_KIND,
        KIND_EDIT,
        ARG_PERMISSION_LOCATIONS,
        &location,
        ARG_PROMPT_WAIT_FOR,
        &gate_text,
    ]);
    save_agent(
        &rig,
        "cmd-a69-10",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let request = turn_request(
        "thread-a69-10",
        &rig.workspace,
        PermissionMode::AcceptEdits,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let mut guard = FolderModeGuard::lock(rig.workspace.clone()).expect("lock project folder");
    if std::fs::read_dir(&rig.workspace).is_ok() {
        guard.restore().expect("restore project folder");
        std::fs::write(&gate, SAMPLE_TEXT).expect("release prompt gate");
        stop_rig(rig).await;
        panic!(
            "project folder stayed readable after chmod 000 so unreadable folder proof requires a non-root user"
        );
    }
    std::fs::write(&gate, SAMPLE_TEXT).expect("release prompt gate");
    let record = finish_declined_turn(&rig, &mut events, &turn_id).await;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    guard.restore().expect("restore project folder");
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A70, B189 and B202. Show the title for an untyped call.
async fn spec05_a70_02_untyped_call_asks_and_shows_title() {
    let rig = start_rig("proof-a70-02", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": UPDATE_TOOL_CALL,
        "toolCallId": UNTYPED_TOOL,
        "title": UNTYPED_TITLE,
        "status": STATUS_PENDING,
    }));
    let permission = json!({"toolCallId": UNTYPED_TOOL});
    let record = run_decline_case(&rig, "a70-02", full_raw_args(&[early], &permission)).await;
    assert_eq!(record.kind, RequestKind::Command);
    assert_eq!(record.tool_kind, ToolKind::Other);
    assert_eq!(record.status, ApprovalStatus::Pending);
    assert_eq!(record.prompt, UNTYPED_TITLE);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A71, B190 and B194. Ask when newPath is a JSON array.
async fn spec05_a71_07_array_new_path_asks_under_accept_edits() {
    let rig = start_rig("proof-a71-07", fast_config()).await;
    let inside = inside_path(&rig, INSIDE_FILE);
    let inside_other = inside_path(&rig, OTHER_FILE);
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "locations": [{"path": inside.clone()}],
        "rawInput": {"path": inside, "newPath": [inside_other]},
    });
    let record = run_decline_case(&rig, "a71-07", full_raw_args(&[], &tool_call)).await;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    assert!(record.paths_unknown);
    assert_eq!(record.changed_paths, ChangedPaths::Unknown);
    stop_rig(rig).await;
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A74, B191 and B199. Ask for a Windows git index stream path.
async fn spec05_a74_12_windows_git_index_allocation_asks_under_accept_edits() {
    let rig = start_rig("proof-a74-12", fast_config()).await;
    std::fs::create_dir_all(rig.workspace.join(GIT_DIR)).expect("create git folder");
    let location = format!(
        "{}\\{GIT_INDEX_STREAM_PATH}",
        rig.workspace.to_string_lossy()
    );
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "locations": [{"path": location}],
    });
    let record = run_decline_case(&rig, "a74-12", full_raw_args(&[], &tool_call)).await;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    assert!(record.paths_unknown);
    assert_eq!(record.changed_paths, ChangedPaths::Unknown);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A75 and B191. Ask after a string line value on an update.
async fn spec05_a75_02_string_location_line_update_asks_on_id_only_permission() {
    let rig = start_rig("proof-a75-02", fast_config()).await;
    let inside = inside_path(&rig, INSIDE_FILE);
    let first = raw_early_update(json!({
        "sessionUpdate": UPDATE_TOOL_CALL,
        "toolCallId": LINE_EDIT_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "locations": [{"path": inside.clone()}],
    }));
    let second = raw_early_update(json!({
        "sessionUpdate": UPDATE_TOOL_CALL_UPDATE,
        "toolCallId": LINE_EDIT_TOOL,
        "locations": [{"path": inside, "line": LINE_NUMBER_TEXT}],
    }));
    let permission = json!({"toolCallId": LINE_EDIT_TOOL});
    let record =
        run_decline_case(&rig, "a75-02", full_raw_args(&[first, second], &permission)).await;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    assert!(record.paths_unknown);
    assert_eq!(record.changed_paths, ChangedPaths::Unknown);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A1 and B3. Mark paths unknown beside a pathless sibling diff.
async fn spec12_a1_12_good_diff_beside_pathless_diff_asks_with_unknown_paths() {
    let rig = start_rig("proof-12-a1-12", fast_config()).await;
    let inside = inside_path(&rig, INSIDE_FILE);
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "content": [
            {"type": "diff", "path": inside.clone(), "newText": GOOD_DIFF_TEXT},
            {"type": "diff", "newText": MISSING_PATH_TEXT},
        ],
    });
    let record = run_decline_case(&rig, "12-a1-12", full_raw_args(&[], &tool_call)).await;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    assert!(record.paths_unknown);
    assert_eq!(record.changed_paths, ChangedPaths::Unknown);
    assert!(
        record.prompt.contains(&inside),
        "expected good path in prompt: {:?}",
        record.prompt
    );
    stop_rig(rig).await;
}
