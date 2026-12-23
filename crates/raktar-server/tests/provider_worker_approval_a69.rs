mod common;
mod provider_worker_support;

use std::fs;
use std::path::{Path, PathBuf};

use provider_worker_support::*;
use raktar_core::{RequestKind, ToolKind};
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ApprovalStatus, ProviderEvent, ProviderTurnStatus};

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
            eprintln!("skipping link test: cannot create directory link: {error}");
            None
        }
    }
}

async fn run_location_case(rig: &WorkerRig, name: &str, location: &str, expect_pending: bool) {
    let binary = fake_agent_path();
    let full_args = args(&[
        "--turn-script",
        "full",
        "--permission-kind",
        "edit",
        "--permission-locations",
        location,
    ]);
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
        let event = next_event(&mut events, |event| {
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
        Some(record.request_id)
    } else {
        None
    };
    let (status, error, items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let expected = if expect_pending {
        "Permission choice: reject-once"
    } else {
        "Permission choice: allow-once"
    };
    assert!(has_text(&items, expected));
    if let Some(request_id) = pending_id {
        let snapshot = rig.workers.snapshot();
        let record = snapshot
            .approvals
            .iter()
            .find(|entry| entry.request_id == request_id)
            .expect("approval record");
        assert_eq!(record.status, ApprovalStatus::Resolved);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B192 and A69.
async fn a69_dangling_link_asks() {
    let rig = start_rig("worker-370-a69-dangling", fast_config()).await;
    let target = rig.home.path.join("missing-target");
    fs::create_dir_all(&target).expect("create target folder");
    let link = rig.workspace.join("dangling-link");
    let guard = link_or_skip(&target, &link);
    if guard.is_none() {
        stop_rig(rig).await;
        return;
    }
    fs::remove_dir(&target).expect("remove target folder");
    let location = link.join("file.txt").to_string_lossy().into_owned();
    run_location_case(&rig, "a69-dangling", &location, true).await;
    drop(guard);
    stop_rig(rig).await;
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B192 and A69.
async fn a69_windows_capital_project_path_passes() {
    let rig = start_rig("worker-370-a69-capital", fast_config()).await;
    fs::write(rig.workspace.join("inside.txt"), "text").expect("write inside file");
    let upper = rig.workspace.to_string_lossy().to_uppercase();
    let location = Path::new(&upper)
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    run_location_case(&rig, "a69-capital", &location, false).await;
    stop_rig(rig).await;
}
