mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus};
use serde_json::{Value, json};

const SCRIPTED_SESSION: &str = "scripted-session";
const SCRIPTED_TOOL: &str = "scripted-tool";

fn inside_path(rig: &WorkerRig, name: &str) -> String {
    rig.workspace.join(name).to_string_lossy().into_owned()
}

fn raw_early_update(update: Value) -> Value {
    json!({
        "sessionId": SCRIPTED_SESSION,
        "update": update,
    })
}

async fn record_for_raw_case(
    rig: &WorkerRig,
    name: &str,
    early: Vec<Value>,
    tool_call: Value,
) -> String {
    let binary = fake_agent_path();
    let mut full_args = args(&["--turn-script", "full"]);
    for update in early {
        full_args.push("--raw-early-update".to_owned());
        full_args.push(update.to_string());
    }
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
    let event = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval card");
    };
    let text = format!("{record:?}");
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id,
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let (status, error, _items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    text
}

fn raw_update_args(early: Vec<Value>, tool_call: Value) -> Vec<String> {
    let mut full_args = args(&["--turn-script", "full"]);
    for update in early {
        full_args.push("--raw-early-update".to_owned());
        full_args.push(update.to_string());
    }
    full_args.push("--raw-permission-tool-call".to_owned());
    full_args.push(tool_call.to_string());
    full_args
}

async fn raw_update_case(rig: &WorkerRig, name: &str, early: Vec<Value>, expect_pending: bool) {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside_path(rig, "inside.txt")}],
    });
    let full_args = raw_update_args(early, tool_call);
    save_agent(
        rig,
        &format!("cmd-{name}"),
        agent_settings(&fake_agent_path(), &full_args),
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
    if expect_pending {
        let event = next_event(&mut events, |event| {
            matches!(event, ProviderEvent::ApprovalRequested(_))
        })
        .await;
        let ProviderEvent::ApprovalRequested(record) = event else {
            panic!("expected approval card");
        };
        let reply = rig
            .workers
            .answer_request(RequestAnswer {
                request_id: record.request_id,
                decision: ApprovalDecision::Decline,
            })
            .await;
        assert_eq!(reply, RequestAnswerReply::Answered);
    }
    let (status, error, items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let expected = if expect_pending {
        "Permission choice: reject-once"
    } else {
        "Permission choice: allow-once"
    };
    assert!(has_text(&items, expected));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191.
async fn b191_unknown_update_without_id_keeps_accept_edits() {
    let rig = start_rig("worker-370-unknown-kind", fast_config()).await;
    let early = vec![raw_early_update(json!({ "sessionUpdate": "future_kind" }))];
    raw_update_case(&rig, "unknown-kind", early, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191.
async fn b191_unreadable_message_chunk_keeps_accept_edits() {
    let rig = start_rig("worker-370-unknown-chunk", fast_config()).await;
    let early = vec![raw_early_update(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "future_block"},
    }))];
    raw_update_case(&rig, "unknown-chunk", early, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191.
async fn b191_unknown_update_with_id_marks_this_call() {
    let rig = start_rig("worker-370-unknown-kind-id", fast_config()).await;
    let early = vec![raw_early_update(json!({
        "sessionUpdate": "future_kind",
        "toolCallId": SCRIPTED_TOOL,
    }))];
    raw_update_case(&rig, "unknown-kind-id", early, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191.
async fn b191_update_without_session_update_asks() {
    let rig = start_rig("worker-370-no-session-update", fast_config()).await;
    let early = vec![raw_early_update(json!({}))];
    raw_update_case(&rig, "no-session-update", early, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B194 and B199.
async fn b194_record_keeps_new_path_when_call_asks() {
    let rig = start_rig("worker-370-record-new-path", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let outside = rig
        .home
        .path
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside.clone()}],
        "rawInput": {"path": inside, "newPath": outside.clone()},
    });
    let text = record_for_raw_case(&rig, "record-new-path", Vec::new(), tool_call).await;
    assert!(text.contains("against_paths"));
    assert!(text.contains("readable_paths"));
    assert!(text.contains("paths_unknown: false"));
    assert!(text.contains(&format!("{outside:?}")));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and B194.
async fn b191_record_keeps_the_readable_path_when_paths_are_unknown() {
    let rig = start_rig("worker-370-record-unknown", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside.clone()}, {"line": 4}],
    });
    let text = record_for_raw_case(&rig, "record-unknown", Vec::new(), tool_call).await;
    assert!(text.contains("changed_paths: Unknown"));
    assert!(text.contains("against_paths: Unknown"));
    assert!(text.contains("readable_paths"));
    assert!(text.contains("paths_unknown: true"));
    assert!(text.contains(&format!("{inside:?}")));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B188 and B193.
async fn b193_non_text_kind_does_not_keep_the_earlier_read_kind() {
    let rig = start_rig("worker-370-record-kind", fast_config()).await;
    let inside = inside_path(&rig, "inside.txt");
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "kind": "read",
        "locations": [{"path": inside.clone()}],
    }));
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": 42,
        "locations": [{"path": inside.clone()}],
    });
    let text = record_for_raw_case(&rig, "record-kind", vec![early], tool_call).await;
    assert!(text.contains("tool_kind: Other"));
    stop_rig(rig).await;
}
