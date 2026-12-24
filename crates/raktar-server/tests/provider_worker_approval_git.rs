mod common;
mod provider_worker_support;

use std::fs;
use std::path::{Path, PathBuf};

use provider_worker_support::*;
use raktar_core::{RequestKind, ToolKind};
use raktar_messages::{
    ApprovalDecision, FailureItem, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ProviderActivityItem, ProviderEvent, ProviderTurnStatus};
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, error::RecvError};

struct TurnEndResult {
    status: ProviderTurnStatus,
    error: Option<FailureItem>,
    items: Vec<ProviderActivityItem>,
    resolved: bool,
}

async fn wait_turn_end_and_approval(
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    expected_request: Option<&str>,
) -> TurnEndResult {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut items = Vec::new();
    let mut resolved = false;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for turn end");
        let event = match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(event)) => event,
            Ok(Err(RecvError::Lagged(_))) => continue,
            Ok(Err(RecvError::Closed)) => panic!("provider event channel closed"),
            Err(_) => panic!("timed out waiting for turn end"),
        };
        match event {
            ProviderEvent::Activity {
                turn_id: id, item, ..
            } if id == turn_id => items.push(item),
            ProviderEvent::ApprovalRequested(record)
                if expected_request.is_none() && record.turn_id == turn_id =>
            {
                panic!("unexpected approval request for turn {turn_id}")
            }
            ProviderEvent::ApprovalResolved { request_id }
                if expected_request == Some(request_id.as_str()) =>
            {
                resolved = true
            }
            ProviderEvent::TurnEnded {
                turn_id: id,
                status,
                error,
                ..
            } if id == turn_id => {
                return TurnEndResult {
                    status,
                    error,
                    items,
                    resolved,
                };
            }
            _ => {}
        }
    }
}

async fn answer_git_card(
    rig: &WorkerRig,
    events: &mut broadcast::Receiver<ProviderEvent>,
) -> String {
    let event = next_event(events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval card");
    };
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.tool_kind, ToolKind::Edit);
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id.clone(),
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    record.request_id
}

const SCRIPTED_TOOL: &str = "scripted-tool";

struct DirLink {
    path: PathBuf,
}

impl DirLink {
    fn create(target: &Path, link: &Path) -> std::io::Result<Self> {
        create_dir_link(target, link)?;
        Ok(Self {
            path: link.to_path_buf(),
        })
    }
}

impl Drop for DirLink {
    fn drop(&mut self) {
        remove_dir_link(&self.path);
    }
}

#[cfg(windows)]
fn create_dir_link(target: &Path, link: &Path) -> std::io::Result<()> {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        return Ok(());
    }
    std::os::windows::fs::symlink_dir(target, link)
}

#[cfg(unix)]
fn create_dir_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn remove_dir_link(link: &Path) {
    let _ = fs::remove_dir(link);
}

#[cfg(unix)]
fn remove_dir_link(link: &Path) {
    let _ = fs::remove_file(link);
}

fn link_or_skip(target: &Path, link: &Path) -> Option<DirLink> {
    match DirLink::create(target, link) {
        Ok(link) => Some(link),
        Err(error) => {
            eprintln!("skipping .git link test: cannot create directory link: {error}");
            None
        }
    }
}

fn location_tool_call(locations: Value) -> Value {
    json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "status": "pending",
        "locations": locations,
    })
}

async fn run_git_case(rig: &WorkerRig, name: &str, tool_call: Value, expect_pending: bool) {
    let binary = fake_agent_path();
    let mut full_args = args(&["--turn-script", "full"]);
    full_args.push("--raw-permission-tool-call".to_owned());
    full_args.push(tool_call.to_string());
    save_agent(
        rig,
        &format!("cmd-{name}"),
        agent_settings(&binary, &full_args),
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
    let pending_id = if expect_pending {
        Some(answer_git_card(rig, &mut events).await)
    } else {
        None
    };
    let outcome = wait_turn_end_and_approval(&mut events, &turn_id, pending_id.as_deref()).await;
    assert_eq!(outcome.status, ProviderTurnStatus::Completed);
    assert!(outcome.error.is_none());
    let expected = if expect_pending {
        "Permission choice: reject-once"
    } else {
        "Permission choice: allow-once"
    };
    assert!(has_text(&outcome.items, expected));
    if pending_id.is_some() {
        assert!(outcome.resolved);
    }
    assert!(rig.workers.snapshot().approvals.is_empty());
}

fn inside_path(rig: &WorkerRig, name: &str) -> String {
    rig.workspace.join(name).to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B199 and A74.
async fn b199_a74_git_link_inside_project_asks() {
    let rig = start_rig("worker-370-git-link", fast_config()).await;
    let target = rig.workspace.join("target");
    fs::create_dir_all(&target).expect("create target folder");
    let link = rig.workspace.join(".git");
    let Some(guard) = link_or_skip(&target, &link) else {
        stop_rig(rig).await;
        return;
    };
    let location = link.join("file.txt").to_string_lossy().into_owned();
    let tool_call = location_tool_call(json!([{"path": location}]));
    run_git_case(&rig, "git-link", tool_call, true).await;
    drop(guard);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B194, B199 and A74.
async fn b199_a74_new_path_below_git_asks() {
    let rig = start_rig("worker-370-git-new-path", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let git_path = rig
        .workspace
        .join(".git")
        .join("config")
        .to_string_lossy()
        .into_owned();
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "status": "pending",
        "locations": [{"path": inside.clone()}],
        "rawInput": {"path": inside, "newPath": git_path},
    });
    run_git_case(&rig, "git-new-path", tool_call, true).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B199 and A74.
async fn b199_a74_git_trailing_dot_asks() {
    let rig = start_rig("worker-370-git-dot", fast_config()).await;
    fs::create_dir_all(rig.workspace.join(".git")).expect("create git folder");
    let location = rig
        .workspace
        .join(".git.")
        .join("config")
        .to_string_lossy()
        .into_owned();
    let tool_call = location_tool_call(json!([{"path": location}]));
    run_git_case(&rig, "git-dot", tool_call, true).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B199 and A74.
async fn b199_a74_git_trailing_space_asks() {
    let rig = start_rig("worker-370-git-space", fast_config()).await;
    fs::create_dir_all(rig.workspace.join(".git")).expect("create git folder");
    let location = rig
        .workspace
        .join(".git ")
        .join("hooks")
        .join("pre-commit")
        .to_string_lossy()
        .into_owned();
    let tool_call = location_tool_call(json!([{"path": location}]));
    run_git_case(&rig, "git-space", tool_call, true).await;
    stop_rig(rig).await;
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191, B199 and A74.
async fn b199_a74_windows_alternate_stream_asks() {
    let rig = start_rig("worker-370-git-stream", fast_config()).await;
    let file = rig.workspace.join("file.txt");
    fs::write(&file, "text").expect("write file");
    let location = format!("{}:hidden", file.to_string_lossy());
    let tool_call = location_tool_call(json!([{"path": location}]));
    run_git_case(&rig, "git-stream", tool_call, true).await;
    stop_rig(rig).await;
}
