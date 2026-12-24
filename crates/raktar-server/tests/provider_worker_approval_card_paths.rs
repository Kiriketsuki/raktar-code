mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_core::{ChangedPaths, RequestKind};
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ApprovalRequestRecord, ProviderEvent, ProviderTurnStatus};
use serde_json::json;

const SCRIPTED_TOOL: &str = "scripted-tool";

fn inside_path(rig: &WorkerRig, name: &str) -> String {
    rig.workspace.join(name).to_string_lossy().into_owned()
}

async fn card_record<F>(name: &str, build: F) -> ApprovalRequestRecord
where
    F: FnOnce(&WorkerRig) -> (Vec<String>, PermissionMode),
{
    let rig = start_rig(name, fast_config()).await;
    let (agent_args, mode) = build(&rig);
    save_agent(
        &rig,
        "cmd-card",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let request = turn_request(
        &format!("thread-{name}"),
        &rig.workspace,
        mode,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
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
            request_id: record.request_id.clone(),
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    stop_rig(rig).await;
    record
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A1 and B3. A file change card shows an earlier update path and a request path together.
async fn spec12_a1_b3_file_change_shows_earlier_update_and_request_paths() {
    let mut paths = (String::new(), String::new());
    let record = card_record("worker-card-earlier", |rig| {
        let inside = inside_path(rig, "inside.txt");
        let outside = rig
            .home
            .path
            .join("outside.txt")
            .to_string_lossy()
            .into_owned();
        let agent_args = args(&[
            "--turn-script",
            "full",
            "--permission-kind",
            "edit",
            "--permission-earlier-paths",
            &outside,
            "--permission-locations",
            &inside,
        ]);
        paths = (inside, outside);
        (agent_args, PermissionMode::AskFirst)
    })
    .await;
    let (inside, outside) = paths;
    assert_eq!(record.kind, RequestKind::FileChange);
    assert!(!record.paths_unknown);
    let lines: Vec<&str> = record.prompt.lines().collect();
    assert_eq!(lines.len(), 3, "card detail: {:?}", record.prompt);
    assert!(
        lines.contains(&inside.as_str()),
        "detail: {:?}",
        record.prompt
    );
    assert!(
        lines.contains(&outside.as_str()),
        "detail: {:?}",
        record.prompt
    );
    assert!(lines.contains(&"echo hello"), "detail: {:?}", record.prompt);
    match &record.changed_paths {
        ChangedPaths::Known(paths) => {
            assert!(paths.contains(&inside));
            assert!(paths.contains(&outside));
            assert_eq!(paths.len(), 2);
        }
        other => panic!("expected known paths, got {other:?}"),
    }
}

fn raw_card_args(inside: &str, bad_path: &str) -> Vec<String> {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": "Edit",
        "kind": "edit",
        "locations": [{"path": inside}, {"path": bad_path}],
    });
    args(&[
        "--turn-script",
        "full",
        "--raw-permission-tool-call",
        &tool_call.to_string(),
    ])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A1 and B3. A file change card shows a good path beside an unreadable path.
async fn spec12_a1_b3_file_change_shows_good_path_beside_unreadable_path() {
    let mut bad_paths = vec!["~/x"];
    if cfg!(windows) {
        bad_paths.push("file.txt:hidden");
    }
    for (index, bad_path) in bad_paths.into_iter().enumerate() {
        let mut inside = String::new();
        let record = card_record(&format!("worker-card-unreadable-{index}"), |rig| {
            inside = inside_path(rig, "inside.txt");
            (raw_card_args(&inside, bad_path), PermissionMode::AskFirst)
        })
        .await;
        assert_eq!(record.kind, RequestKind::FileChange);
        assert!(record.paths_unknown);
        let lines: Vec<&str> = record.prompt.lines().collect();
        assert!(
            lines.contains(&inside.as_str()),
            "detail: {:?}",
            record.prompt
        );
        assert!(lines.contains(&bad_path), "detail: {:?}", record.prompt);
    }
}
