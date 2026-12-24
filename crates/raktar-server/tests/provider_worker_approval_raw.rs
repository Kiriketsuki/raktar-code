mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_core::{RequestKind, ToolKind};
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

fn edit_tool_call(rig: &WorkerRig) -> Value {
    json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "status": "pending",
        "locations": [{"path": inside_path(rig, "inside.txt")}],
    })
}

fn raw_early_update(update: Value) -> Value {
    json!({
        "sessionId": SCRIPTED_SESSION,
        "update": update,
    })
}

async fn answer_raw_approval(
    rig: &WorkerRig,
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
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
            decision: ApprovalDecision::Approve,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    record.request_id
}

async fn run_raw_ask_case(rig: &WorkerRig, thread_id: &str, early: Vec<Value>, tool_call: Value) {
    let binary = fake_agent_path();
    let mut full_args = args(&["--turn-script", "full"]);
    full_args.push("--tool-call-kind".to_owned());
    full_args.push("edit".to_owned());
    for update in early {
        full_args.push("--raw-early-update".to_owned());
        full_args.push(update.to_string());
    }
    full_args.push("--raw-permission-tool-call".to_owned());
    full_args.push(tool_call.to_string());
    save_agent(
        rig,
        &format!("cmd-{thread_id}"),
        agent_settings(&binary, &full_args),
    )
    .await;
    let request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AcceptEdits,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    let request_id = answer_raw_approval(rig, &mut events).await;
    let _ = next_event(&mut events, |event| {
        matches!(
            event,
            ProviderEvent::ApprovalResolved { request_id: id } if id == &request_id
        )
    })
    .await;
    let (status, error, _items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(rig.workers.snapshot().approvals.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_request_diff_without_new_text_asks() {
    let rig = start_rig("worker-370-raw-diff-new-text", fast_config()).await;
    let mut tool_call = edit_tool_call(&rig);
    tool_call["content"] = json!([{"type": "diff", "path": inside_path(&rig, "diff.txt")}]);
    run_raw_ask_case(&rig, "thread-raw-diff-new-text", Vec::new(), tool_call).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_request_diff_without_path_asks() {
    let rig = start_rig("worker-370-raw-diff-path", fast_config()).await;
    let mut tool_call = edit_tool_call(&rig);
    tool_call["content"] = json!([{"type": "diff", "newText": "text"}]);
    run_raw_ask_case(&rig, "thread-raw-diff-path", Vec::new(), tool_call).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_request_unknown_content_type_asks() {
    let rig = start_rig("worker-370-raw-content-type", fast_config()).await;
    let mut tool_call = edit_tool_call(&rig);
    tool_call["content"] = json!([{"type": "future_content", "value": 1}]);
    run_raw_ask_case(&rig, "thread-raw-content-type", Vec::new(), tool_call).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_request_location_without_path_asks() {
    let rig = start_rig("worker-370-raw-location-path", fast_config()).await;
    let mut tool_call = edit_tool_call(&rig);
    tool_call["locations"] = json!([
        {"path": inside_path(&rig, "inside.txt")},
        {"line": 4},
    ]);
    run_raw_ask_case(&rig, "thread-raw-location-path", Vec::new(), tool_call).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_earlier_diff_without_new_text_asks() {
    let rig = start_rig("worker-370-raw-earlier-diff-new", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "content": [{"type": "diff", "path": inside_path(&rig, "diff.txt")}],
    }));
    run_raw_ask_case(
        &rig,
        "thread-raw-earlier-diff-new",
        vec![early],
        edit_tool_call(&rig),
    )
    .await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_earlier_diff_without_path_asks() {
    let rig = start_rig("worker-370-raw-earlier-diff-path", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "content": [{"type": "diff", "newText": "text"}],
    }));
    run_raw_ask_case(
        &rig,
        "thread-raw-earlier-diff-path",
        vec![early],
        edit_tool_call(&rig),
    )
    .await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_earlier_unknown_content_type_asks() {
    let rig = start_rig("worker-370-raw-earlier-content", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "content": [{"type": "future_content", "value": 1}],
    }));
    run_raw_ask_case(
        &rig,
        "thread-raw-earlier-content",
        vec![early],
        edit_tool_call(&rig),
    )
    .await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_earlier_location_without_path_asks() {
    let rig = start_rig("worker-370-raw-earlier-location", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "locations": [{"line": 4}],
    }));
    run_raw_ask_case(
        &rig,
        "thread-raw-earlier-location",
        vec![early],
        edit_tool_call(&rig),
    )
    .await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_locations_object_asks() {
    let rig = start_rig("worker-370-raw-locations-object", fast_config()).await;
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": SCRIPTED_TOOL,
        "locations": [{"path": inside_path(&rig, "inside.txt")}],
    }));
    let mut tool_call = edit_tool_call(&rig);
    tool_call["locations"] = json!({"path": inside_path(&rig, "inside.txt")});
    run_raw_ask_case(&rig, "thread-raw-locations-object", vec![early], tool_call).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B191 and A68.
async fn b191_tool_call_without_title_marks_call_unknown() {
    let rig = start_rig("worker-370-raw-no-title", fast_config()).await;
    let external = rig
        .home
        .path
        .join("outside.txt")
        .to_string_lossy()
        .into_owned();
    let early = raw_early_update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": SCRIPTED_TOOL,
        "kind": "edit",
        "locations": [{"path": external}],
    }));
    run_raw_ask_case(
        &rig,
        "thread-raw-no-title",
        vec![early],
        edit_tool_call(&rig),
    )
    .await;
    stop_rig(rig).await;
}
