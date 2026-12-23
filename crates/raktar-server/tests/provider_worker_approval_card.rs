mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_core::{ChangedPaths, RequestKind};
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ApprovalRequestRecord, ProviderEvent, ProviderTurnStatus};
use serde_json::{Value, json};

const SCRIPTED_TOOL: &str = "scripted-tool";

fn inside_path(rig: &WorkerRig, name: &str) -> String {
    rig.workspace.join(name).to_string_lossy().into_owned()
}

async fn save_raw_agent(rig: &WorkerRig, name: &str, tool_call: &Value) {
    let text = tool_call.to_string();
    save_agent(
        rig,
        name,
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "full",
                "--raw-permission-tool-call",
                text.as_str(),
            ]),
        ),
    )
    .await;
}

async fn answer_declined(
    rig: &WorkerRig,
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    record: ApprovalRequestRecord,
) {
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id,
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let (status, error, _items) = wait_turn_end(events, turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B202 and A76.
async fn a76_approval_record_shows_command_not_title() {
    let rig = start_rig("worker-404-command", fast_config()).await;
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Run the tests",
        "kind": "execute",
        "rawInput": {"command": "echo real command"},
    });
    save_raw_agent(&rig, "cmd-command", &tool_call).await;
    let request = turn_request(
        "thread-command",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let event = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval record");
    };
    assert_eq!(record.kind, RequestKind::Command);
    assert_eq!(record.prompt, "echo real command");
    assert!(!record.prompt.contains("Run the tests"));
    answer_declined(&rig, &mut events, &turn_id, record).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 B3 and A1.
async fn a1_file_change_record_shows_paths_and_command() {
    let rig = start_rig("worker-404-file-change", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside.clone()}],
        "rawInput": {"path": inside.clone(), "command": "create"},
    });
    save_raw_agent(&rig, "cmd-file-change", &tool_call).await;
    let request = turn_request(
        "thread-file-change",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let event = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval record");
    };
    assert_eq!(record.kind, RequestKind::FileChange);
    assert_eq!(record.prompt, format!("{inside}\ncreate"));
    assert_eq!(record.changed_paths, ChangedPaths::Known(vec![inside]));
    answer_declined(&rig, &mut events, &turn_id, record).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 B3 and A1: an inside file change with a command still passes.
async fn a1_file_change_with_command_passes_under_accept_edits() {
    let rig = start_rig("worker-404-accept-edits", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside.clone()}],
        "rawInput": {"path": inside.clone(), "command": "create"},
    });
    save_raw_agent(&rig, "cmd-accept-edits", &tool_call).await;
    let request = turn_request(
        "thread-accept-edits",
        &rig.workspace,
        PermissionMode::AcceptEdits,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let approvals_before = rig.workers.snapshot().approvals.len();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let (status, error, items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(has_text(&items, "Permission choice: allow-once"));
    assert_eq!(rig.workers.snapshot().approvals.len(), approvals_before);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B193 and A77: kind white space trims and a blank kind is left out.
async fn b193_kind_trims_and_blank_kind_keeps_the_earlier_kind() {
    let rig = start_rig("worker-404-kind", fast_config()).await;
    for (index, kind) in ["  execute  ", "   "].into_iter().enumerate() {
        let tool_call = json!({
            "toolCallId": SCRIPTED_TOOL,
            "title": "Run",
            "kind": kind,
        });
        save_raw_agent(&rig, &format!("cmd-kind-{index}"), &tool_call).await;
        let request = turn_request(
            &format!("thread-kind-{index}"),
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        );
        let mut events = rig.workers.subscribe();
        let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
        let event = next_event(&mut events, |event| {
            matches!(event, ProviderEvent::ApprovalRequested(_))
        })
        .await;
        let ProviderEvent::ApprovalRequested(record) = event else {
            panic!("expected approval record");
        };
        assert_eq!(record.tool_kind, raktar_core::ToolKind::Execute);
        answer_declined(&rig, &mut events, &turn_id, record).await;
    }
    stop_rig(rig).await;
}
