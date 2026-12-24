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

struct ApprovalCase {
    args: Vec<String>,
    mode: PermissionMode,
    locations: Vec<String>,
    tool_kind: ToolKind,
    expected_kind: RequestKind,
    answer: Option<ApprovalDecision>,
    expected: &'static str,
    expected_prompt: Option<&'static str>,
    expect_pending: bool,
}

fn tool_kind_flag(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Read => "read",
        ToolKind::Edit => "edit",
        ToolKind::Delete => "delete",
        ToolKind::Move => "move",
        ToolKind::Search => "search",
        ToolKind::Execute => "execute",
        ToolKind::Think => "think",
        ToolKind::SwitchMode => "switch-mode",
        ToolKind::Fetch => "fetch",
        ToolKind::Other => "other",
    }
}

fn case_args(case: &ApprovalCase) -> Vec<String> {
    let mut full_args = args(&["--turn-script", "full"]);
    if !case.args.iter().any(|arg| arg == "--permission-id-only") {
        full_args.push("--permission-kind".to_owned());
        full_args.push(tool_kind_flag(case.tool_kind).to_owned());
    }
    if !case.locations.is_empty() {
        full_args.push("--permission-locations".to_owned());
        full_args.push(case.locations.join("|"));
    }
    full_args.extend(case.args.iter().cloned());
    full_args
}

async fn answer_card(
    rig: &WorkerRig,
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    index: usize,
    case: &ApprovalCase,
) -> String {
    let event = next_event(events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("case {index}: expected approval card");
    };
    assert_eq!(record.kind, case.expected_kind, "case {index}");
    assert_eq!(record.tool_kind, case.tool_kind, "case {index}");
    if let Some(expected_prompt) = case.expected_prompt {
        assert_eq!(record.prompt, expected_prompt, "case {index}");
    }
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id.clone(),
            decision: case.answer.expect("answer"),
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered, "case {index}");
    record.request_id
}

async fn run_case(rig: &WorkerRig, index: usize, case: ApprovalCase) {
    let binary = fake_agent_path();
    let full_args = case_args(&case);
    save_agent(
        rig,
        &format!("cmd-370-{index}"),
        agent_settings(&binary, &full_args),
    )
    .await;
    let request = turn_request(
        &format!("thread-370-{index}"),
        &rig.workspace,
        case.mode,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let approvals_before = rig.workers.snapshot().approvals.len();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    let pending_id = if case.expect_pending {
        Some(answer_card(rig, &mut events, index, &case).await)
    } else {
        None
    };
    let outcome = wait_turn_end_and_approval(&mut events, &turn_id, pending_id.as_deref()).await;
    assert_eq!(
        outcome.status,
        ProviderTurnStatus::Completed,
        "case {index}"
    );
    assert!(outcome.error.is_none(), "case {index}");
    assert!(
        has_text(&outcome.items, case.expected),
        "case {index} expected {:?}",
        case.expected
    );
    let snapshot = rig.workers.snapshot();
    if pending_id.is_some() {
        assert!(
            outcome.resolved,
            "case {index} expected approval resolved event"
        );
        assert!(snapshot.approvals.is_empty(), "case {index}");
    } else {
        assert_eq!(
            snapshot.approvals.len(),
            approvals_before,
            "case {index} must create no approval request"
        );
    }
}

fn accept_case(locations: Vec<String>, tool_kind: ToolKind, expect_pending: bool) -> ApprovalCase {
    ApprovalCase {
        args: Vec::new(),
        mode: PermissionMode::AcceptEdits,
        locations,
        tool_kind,
        expected_kind: RequestKind::FileChange,
        answer: expect_pending.then_some(ApprovalDecision::Decline),
        expected: if expect_pending {
            "Permission choice: reject-once"
        } else {
            "Permission choice: allow-once"
        },
        expected_prompt: None,
        expect_pending,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B31, B188 and A67.
async fn b31_fetch_shows_approval_card_under_ask_first_and_accept_edits() {
    let rig = start_rig("worker-370-fetch", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let cases = vec![
        ApprovalCase {
            args: Vec::new(),
            mode: PermissionMode::AskFirst,
            locations: vec![inside.clone()],
            tool_kind: ToolKind::Fetch,
            expected_kind: RequestKind::FileRead,
            answer: Some(ApprovalDecision::Approve),
            expected: "Permission choice: allow-once",
            expected_prompt: None,
            expect_pending: true,
        },
        ApprovalCase {
            args: Vec::new(),
            mode: PermissionMode::AcceptEdits,
            locations: vec![inside],
            tool_kind: ToolKind::Fetch,
            expected_kind: RequestKind::FileRead,
            answer: Some(ApprovalDecision::Decline),
            expected: "Permission choice: reject-once",
            expected_prompt: None,
            expect_pending: true,
        },
    ];
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B34, B189, B192 and A69.
async fn b34_accept_edits_resolves_links() {
    let rig = start_rig("worker-370-links", fast_config()).await;
    let outside = rig.home.path.join("outside");
    fs::create_dir_all(&outside).expect("create outside folder");
    fs::write(outside.join("file.txt"), "outside").expect("write outside file");
    let inside_target = rig.workspace.join("inside");
    fs::create_dir_all(&inside_target).expect("create inside folder");
    let outside_link = rig.workspace.join("outside-link");
    let Some(_outside_guard) = link_or_skip(&outside, &outside_link) else {
        stop_rig(rig).await;
        return;
    };
    let inside_link = rig.workspace.join("inside-link");
    let Some(_inside_guard) = link_or_skip(&inside_target, &inside_link) else {
        stop_rig(rig).await;
        return;
    };
    let cases = vec![
        accept_case(
            vec![outside_link.join("file.txt").to_string_lossy().into_owned()],
            ToolKind::Edit,
            true,
        ),
        accept_case(
            vec![
                outside_link
                    .join("new-file.txt")
                    .to_string_lossy()
                    .into_owned(),
            ],
            ToolKind::Edit,
            true,
        ),
        accept_case(
            vec![inside_link.join("file.txt").to_string_lossy().into_owned()],
            ToolKind::Edit,
            false,
        ),
    ];
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191, B192 and A68.
async fn b34_accept_edits_checks_relative_and_unresolved_paths() {
    let rig = start_rig("worker-370-paths", fast_config()).await;
    let inside_file = rig.workspace.join("file.txt");
    fs::write(&inside_file, "inside").expect("write inside file");
    let inside = inside_file.to_string_lossy().into_owned();
    let outside = rig
        .home
        .path
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let parent_file = inside_file.join("child.txt");
    let parent_with_dot = rig
        .workspace
        .join("inside")
        .join("..")
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let mut cases = vec![
        accept_case(vec![inside.clone()], ToolKind::Edit, false),
        accept_case(
            vec![rig.workspace.to_string_lossy().into_owned()],
            ToolKind::Edit,
            true,
        ),
        accept_case(
            vec![
                rig.workspace
                    .join("new-file.txt")
                    .to_string_lossy()
                    .into_owned(),
            ],
            ToolKind::Edit,
            false,
        ),
        accept_case(vec!["src/lib.rs".to_owned()], ToolKind::Edit, false),
        accept_case(vec!["~/outside.txt".to_owned()], ToolKind::Edit, true),
        accept_case(
            vec!["https://example.com/file.txt".to_owned()],
            ToolKind::Edit,
            true,
        ),
        accept_case(vec!["C:relative.txt".to_owned()], ToolKind::Edit, true),
        accept_case(
            vec![parent_file.to_string_lossy().into_owned()],
            ToolKind::Edit,
            true,
        ),
        accept_case(vec![parent_with_dot], ToolKind::Edit, true),
        accept_case(vec![inside, outside], ToolKind::Edit, true),
    ];
    cases.push(accept_case(
        vec!["sub\\file.txt".to_owned()],
        ToolKind::Edit,
        !cfg!(windows),
    ));
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B190, B191 and A68.
async fn b34_accept_edits_collects_diffs_and_earlier_updates() {
    let rig = start_rig("worker-370-changed-paths", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let outside = rig
        .home
        .path
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let extra_sources = [
        ("--permission-diff-paths", outside.clone()),
        ("--permission-earlier-paths", outside),
    ];
    let mut cases = vec![accept_case(vec![inside.clone()], ToolKind::Edit, false)];
    for (flag, path) in extra_sources {
        let mut case = accept_case(vec![inside.clone()], ToolKind::Edit, true);
        case.args = vec![flag.to_owned(), path];
        cases.push(case);
    }
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b34_accept_edits_reads_path_and_new_path_fields() {
    let rig = start_rig("worker-370-input-paths", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let outside = rig
        .home
        .path
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let mut case = accept_case(vec![inside.clone()], ToolKind::Edit, true);
    case.args = vec![
        "--permission-input-paths".to_owned(),
        format!("{inside}|{outside}"),
    ];
    run_case(&rig, 0, case).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B193 and A70.
async fn b193_a70_earlier_tool_call_fields_fill_the_request() {
    let rig = start_rig("worker-370-fields", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let mut earlier_edit = accept_case(Vec::new(), ToolKind::Edit, false);
    earlier_edit.args = vec![
        "--tool-call-kind".to_owned(),
        "edit".to_owned(),
        "--tool-call-locations".to_owned(),
        inside,
        "--permission-id-only".to_owned(),
    ];
    run_case(&rig, 0, earlier_edit).await;
    let earlier_title = ApprovalCase {
        args: vec![
            "--tool-call-title".to_owned(),
            "Earlier edit title".to_owned(),
            "--tool-call-no-kind".to_owned(),
            "--permission-id-only".to_owned(),
        ],
        mode: PermissionMode::AcceptEdits,
        locations: Vec::new(),
        tool_kind: ToolKind::Other,
        expected_kind: RequestKind::Command,
        answer: Some(ApprovalDecision::Approve),
        expected: "Permission choice: allow-once",
        expected_prompt: Some("echo hello"),
        expect_pending: true,
    };
    run_case(&rig, 1, earlier_title).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_unknown_changed_paths_ask_under_accept_edits() {
    let rig = start_rig("worker-370-b191", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let mut blank = accept_case(Vec::new(), ToolKind::Edit, true);
    blank.args = vec!["--permission-blank-location".to_owned()];
    let mut nul = accept_case(vec![inside.clone()], ToolKind::Edit, true);
    nul.args = vec!["--permission-nul-location".to_owned()];
    let mut unknown_content = accept_case(vec![inside.clone()], ToolKind::Edit, true);
    unknown_content.args = vec!["--permission-unknown-content".to_owned()];
    let mut earlier_unknown = accept_case(vec![inside], ToolKind::Edit, true);
    earlier_unknown.args = vec!["--earlier-unknown-content".to_owned()];
    let cases = vec![
        accept_case(Vec::new(), ToolKind::Edit, true),
        blank,
        nul,
        unknown_content,
        earlier_unknown,
    ];
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B195, B196 and A72: Routine actions runs as Ask first for the local agent.
async fn owner_routine_actions_asks_as_ask_first() {
    let rig = start_rig("worker-370-routine", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let execute = ApprovalCase {
        args: Vec::new(),
        mode: PermissionMode::RoutineActions,
        locations: vec![inside.clone()],
        tool_kind: ToolKind::Execute,
        expected_kind: RequestKind::Command,
        answer: Some(ApprovalDecision::Approve),
        expected: "Permission choice: allow-once",
        expected_prompt: None,
        expect_pending: true,
    };
    let mut edit = accept_case(vec![inside], ToolKind::Edit, true);
    edit.mode = PermissionMode::RoutineActions;
    run_case(&rig, 0, execute).await;
    run_case(&rig, 1, edit).await;
    stop_rig(rig).await;
}

fn input_json_args(value: serde_json::Value) -> Vec<String> {
    vec!["--permission-input-json".to_owned(), value.to_string()]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B189, B190, B191 and A68.
async fn b190_b191_deeper_list_null_blank_and_guard_only_input_paths() {
    let rig = start_rig("worker-370-input-roles", fast_config()).await;
    let inside = rig
        .workspace
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let mut deeper = accept_case(Vec::new(), ToolKind::Edit, true);
    deeper.args = input_json_args(serde_json::json!({
        "nested": { "path": inside.clone() }
    }));
    let mut list = accept_case(Vec::new(), ToolKind::Edit, true);
    list.args = input_json_args(serde_json::json!({ "path": [inside.clone()] }));
    let mut null_field = accept_case(vec![inside.clone()], ToolKind::Edit, false);
    null_field.args = input_json_args(serde_json::json!({ "newPath": null }));
    let mut blanks = accept_case(Vec::new(), ToolKind::Edit, true);
    blanks.args = input_json_args(serde_json::json!({ "path": "   " }));
    let mut guard_only = accept_case(Vec::new(), ToolKind::Edit, true);
    guard_only.args = input_json_args(serde_json::json!({ "fileName": inside.clone() }));
    let mut guard_inside = accept_case(Vec::new(), ToolKind::Edit, false);
    guard_inside.args = input_json_args(serde_json::json!({
        "path": inside.clone(),
        "newPath": inside,
    }));
    let cases = vec![deeper, list, null_field, blanks, guard_only, guard_inside];
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[cfg(windows)]
fn without_drive(path: &Path) -> String {
    let text = path.to_string_lossy();
    assert!(text.len() > 2 && text.as_bytes()[1] == b':', "drive prefix");
    text[2..].to_owned()
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_paths_without_a_drive_use_the_workspace_drive() {
    let rig = start_rig("worker-370-no-drive", fast_config()).await;
    let inside_file = rig.workspace.join("file.txt");
    fs::write(&inside_file, "inside").expect("write inside file");
    let outside_file = rig.home.path.join("outside.txt");
    fs::write(&outside_file, "outside").expect("write outside file");
    let cases = vec![
        accept_case(vec![without_drive(&inside_file)], ToolKind::Edit, false),
        accept_case(vec![without_drive(&outside_file)], ToolKind::Edit, true),
    ];
    for (index, case) in cases.into_iter().enumerate() {
        run_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}
