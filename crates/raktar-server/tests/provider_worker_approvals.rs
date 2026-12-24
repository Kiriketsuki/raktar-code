mod common;
mod provider_worker_support;

use provider_worker_support::*;
use raktar_core::RequestKind;
use raktar_messages::{
    ApprovalDecision, FailureItem, PermissionMode, RequestAnswer, RequestAnswerReply,
    TurnStartReply, TurnStopReply, TurnStopRequest, WorkStyle,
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_turn_through_internal_exchanges_streams_activity_answers_one_approval_and_completes() {
    let rig = start_rig("worker-one-turn", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-one",
        agent_settings(
            &binary,
            &args(&["--turn-script", "full", "--models", "model-a=Alpha"]),
        ),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let mut request = turn_request(
        "thread-one",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.model = "model-a".to_string();
    request.user_message = "Run one turn".to_string();
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let mut answered_id = None;
    let mut resolved = false;
    let mut items = Vec::new();
    let (status, error) = loop {
        match next_event(&mut events, |event| {
            matches!(
                event,
                ProviderEvent::Activity { .. }
                    | ProviderEvent::ApprovalRequested(_)
                    | ProviderEvent::ApprovalResolved { .. }
                    | ProviderEvent::TurnEnded { .. }
            )
        })
        .await
        {
            ProviderEvent::Activity {
                turn_id: event_turn,
                item,
                ..
            } if event_turn == turn_id => items.push(item),
            ProviderEvent::ApprovalRequested(record) => {
                assert_eq!(record.kind, RequestKind::Command);
                assert_eq!(record.prompt, "echo hello");
                answered_id = Some(record.request_id.clone());
                let reply = rig
                    .workers
                    .answer_request(RequestAnswer {
                        request_id: record.request_id,
                        decision: ApprovalDecision::Approve,
                    })
                    .await;
                assert_eq!(reply, RequestAnswerReply::Answered);
            }
            ProviderEvent::ApprovalResolved { request_id } => {
                if answered_id.as_deref() == Some(request_id.as_str()) {
                    resolved = true;
                }
            }
            ProviderEvent::TurnEnded {
                turn_id: event_turn,
                status,
                error,
                ..
            } if event_turn == turn_id => break (status, error),
            _ => {}
        }
    };
    assert!(answered_id.is_some());
    assert!(resolved);
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let texts = activity_texts(&items);
    assert!(texts.iter().any(|text| text == "Streaming text."));
    assert!(!texts.iter().any(|text| text == "Stream"));
    assert!(
        texts
            .iter()
            .any(|text| text == "Permission choice: allow-once")
    );
    assert!(texts.iter().any(|text| text == "Done."));
    assert!(
        items
            .iter()
            .any(|item| item.kind == raktar_server::provider_worker::ActivityKind::Command)
    );
    assert!(rig.workers.snapshot().approvals.is_empty());
    stop_rig(rig).await;
}

struct PermissionCase {
    args: Vec<&'static str>,
    mode: PermissionMode,
    locations: Vec<String>,
    answer: Option<ApprovalDecision>,
    expected: &'static str,
    expected_kind: RequestKind,
    expect_pending: bool,
}

async fn run_permission_case(rig: &WorkerRig, index: usize, case: PermissionCase) {
    let binary = fake_agent_path();
    let kind = match case.expected_kind {
        RequestKind::Command => "execute",
        RequestKind::FileRead => "read",
        RequestKind::FileChange => "edit",
    };
    let mut full_args = args(&["--turn-script", "full"]);
    full_args.push("--permission-kind".to_string());
    full_args.push(kind.to_string());
    let mut final_args = if case.locations.is_empty() {
        full_args
    } else {
        let joined = case.locations.join("|");
        let mut with_locations = full_args;
        with_locations.push("--permission-locations".to_string());
        with_locations.push(joined);
        with_locations
    };
    final_args.extend(case.args.iter().map(|value| (*value).to_string()));
    save_agent(
        rig,
        &format!("cmd-a9-{index}"),
        agent_settings(&binary, &final_args),
    )
    .await;
    let thread_id = format!("thread-a9-{index}");
    let request = turn_request(&thread_id, &rig.workspace, case.mode, WorkStyle::Normal);
    let mut events = rig.workers.subscribe();
    let approvals_before = rig.workers.snapshot().approvals.len();
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    let reply = rig.workers.start_turn(request).await;
    let (turn_id, _) = match reply {
        TurnStartReply::Accepted {
            turn_id,
            conversation_id,
        } => (turn_id, conversation_id),
        TurnStartReply::Failed { error } => panic!("case {index} start failed: {error:?}"),
    };
    let mut pending_id = None;
    if case.expect_pending {
        let event = next_event(&mut events, |event| {
            matches!(event, ProviderEvent::ApprovalRequested(_))
        })
        .await;
        if let ProviderEvent::ApprovalRequested(record) = event {
            assert_eq!(record.kind, case.expected_kind, "case {index}");
            assert_eq!(
                record.tool_kind,
                policy_kind(case.expected_kind),
                "case {index}"
            );
            pending_id = Some(record.request_id.clone());
            let reply = rig
                .workers
                .answer_request(RequestAnswer {
                    request_id: record.request_id,
                    decision: case.answer.expect("answer"),
                })
                .await;
            assert_eq!(reply, RequestAnswerReply::Answered);
        }
    }
    let outcome = wait_turn_end_and_approval(&mut events, &turn_id, pending_id.as_deref()).await;
    assert_eq!(
        outcome.status,
        ProviderTurnStatus::Completed,
        "case {index}"
    );
    assert!(outcome.error.is_none(), "case {index}");
    assert!(
        has_text(&outcome.items, case.expected),
        "case {index} expected {:?} in {:?}",
        case.expected,
        activity_texts(&outcome.items)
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

fn policy_kind(kind: RequestKind) -> raktar_core::ToolKind {
    match kind {
        RequestKind::Command => raktar_core::ToolKind::Execute,
        RequestKind::FileRead => raktar_core::ToolKind::Read,
        RequestKind::FileChange => raktar_core::ToolKind::Edit,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b30_b31_b32_b33_b34_b35_b156_approval_rules_under_each_mode() {
    let rig = start_rig("worker-a9", fast_config()).await;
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
    let cases = vec![
        PermissionCase {
            args: vec![],
            mode: PermissionMode::AskFirst,
            locations: Vec::new(),
            answer: None,
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::FileRead,
            expect_pending: false,
        },
        PermissionCase {
            args: vec![],
            mode: PermissionMode::AskFirst,
            locations: Vec::new(),
            answer: Some(ApprovalDecision::Approve),
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::Command,
            expect_pending: true,
        },
        PermissionCase {
            args: vec![],
            mode: PermissionMode::AcceptEdits,
            locations: vec![inside.clone()],
            answer: None,
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::FileChange,
            expect_pending: false,
        },
        PermissionCase {
            args: vec![],
            mode: PermissionMode::AcceptEdits,
            locations: vec![outside],
            answer: Some(ApprovalDecision::Decline),
            expected: "Permission choice: reject-once",
            expected_kind: RequestKind::FileChange,
            expect_pending: true,
        },
        PermissionCase {
            args: vec![],
            mode: PermissionMode::AcceptEdits,
            locations: Vec::new(),
            answer: Some(ApprovalDecision::Approve),
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::FileChange,
            expect_pending: true,
        },
        PermissionCase {
            args: vec![],
            mode: PermissionMode::RoutineActions,
            locations: Vec::new(),
            answer: Some(ApprovalDecision::Approve),
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::Command,
            expect_pending: true,
        },
        PermissionCase {
            args: vec!["--permission-options", "allow-always"],
            mode: PermissionMode::Unrestricted,
            locations: Vec::new(),
            answer: None,
            expected: "Permission choice: allow-always",
            expected_kind: RequestKind::Command,
            expect_pending: false,
        },
        PermissionCase {
            args: vec!["--permission-options", "reject-once"],
            mode: PermissionMode::Unrestricted,
            locations: Vec::new(),
            answer: None,
            expected: "Permission choice: cancelled",
            expected_kind: RequestKind::Command,
            expect_pending: false,
        },
    ];
    for (index, case) in cases.into_iter().enumerate() {
        run_permission_case(&rig, index, case).await;
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b36_b111_denying_sandbox_denies_without_request() {
    let mut config = fast_config();
    config.deny_all_operations = true;
    let rig = start_rig("worker-a9-deny", config).await;
    let binary = fake_agent_path();
    let cases = [
        (
            "reject-once",
            "Permission choice: reject-once",
            "thread-a9-deny-1",
        ),
        (
            "allow-once",
            "Permission choice: cancelled",
            "thread-a9-deny-2",
        ),
    ];
    for (index, (options, expected, thread_id)) in cases.into_iter().enumerate() {
        save_agent(
            &rig,
            &format!("cmd-a9-deny-{index}"),
            agent_settings(
                &binary,
                &args(&[
                    "--turn-script",
                    "full",
                    "--permission-kind",
                    "execute",
                    "--permission-options",
                    options,
                ]),
            ),
        )
        .await;
        let request = turn_request(
            thread_id,
            &rig.workspace,
            PermissionMode::Unrestricted,
            WorkStyle::Normal,
        );
        let before = rig.workers.snapshot().approvals.len();
        let (status, error, items) = simple_turn(&rig, request).await;
        assert_eq!(status, ProviderTurnStatus::Completed);
        assert!(error.is_none());
        assert!(has_text(&items, expected));
        assert_eq!(rig.workers.snapshot().approvals.len(), before);
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a10_b37_b38_b39_b40_b41_e10_answers_stop_close_and_repeat() {
    let rig = start_rig("worker-a10", fast_config()).await;
    let binary = fake_agent_path();
    let full_args = args(&["--turn-script", "full"]);
    save_agent(&rig, "cmd-a10-approve", agent_settings(&binary, &full_args)).await;
    for (decision, expected) in [
        (ApprovalDecision::Approve, "Permission choice: allow-once"),
        (ApprovalDecision::Decline, "Permission choice: reject-once"),
    ] {
        let thread_id = format!("thread-a10-{}", format!("{decision:?}").to_lowercase());
        let mut events = rig.workers.subscribe();
        let (turn_id, _) = start_accepted(
            &rig,
            &mut events,
            turn_request(
                &thread_id,
                &rig.workspace,
                PermissionMode::AskFirst,
                WorkStyle::Normal,
            ),
        )
        .await;
        let request_id = match next_event(&mut events, |event| {
            matches!(event, ProviderEvent::ApprovalRequested(_))
        })
        .await
        {
            ProviderEvent::ApprovalRequested(record) => record.request_id,
            other => panic!("unexpected event: {other:?}"),
        };
        assert_eq!(
            rig.workers
                .answer_request(RequestAnswer {
                    request_id: request_id.clone(),
                    decision,
                })
                .await,
            RequestAnswerReply::Answered
        );
        let repeat = rig
            .workers
            .answer_request(RequestAnswer {
                request_id,
                decision: ApprovalDecision::Approve,
            })
            .await;
        match repeat {
            RequestAnswerReply::Failed { error } => assert_eq!(error.tag, "request-not-found"),
            other => panic!("repeat answer must fail: {other:?}"),
        }
        let missing = rig
            .workers
            .answer_request(RequestAnswer {
                request_id: "missing-request".to_string(),
                decision: ApprovalDecision::Approve,
            })
            .await;
        match missing {
            RequestAnswerReply::Failed { error } => assert_eq!(error.tag, "request-not-found"),
            other => panic!("missing answer must fail: {other:?}"),
        }
        let (status, _, items) = wait_turn_end(&mut events, &turn_id).await;
        assert_eq!(status, ProviderTurnStatus::Completed);
        assert!(has_text(&items, expected));
    }

    save_agent(
        &rig,
        "cmd-a10-no-option",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "full",
                "--permission-options",
                "allow-once",
            ]),
        ),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(
        &rig,
        &mut events,
        turn_request(
            "thread-a10-no-option",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    let request_id = match next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await
    {
        ProviderEvent::ApprovalRequested(record) => record.request_id,
        other => panic!("unexpected event: {other:?}"),
    };
    assert_eq!(
        rig.workers
            .answer_request(RequestAnswer {
                request_id,
                decision: ApprovalDecision::Decline,
            })
            .await,
        RequestAnswerReply::Answered
    );
    let (status, _, items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(has_text(&items, "Permission choice: cancelled"));

    save_agent(&rig, "cmd-a10-stop", agent_settings(&binary, &full_args)).await;
    let mut events = rig.workers.subscribe();
    let (turn_id, conversation_id) = start_accepted(
        &rig,
        &mut events,
        turn_request(
            "thread-a10-stop",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    let request_id = match next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await
    {
        ProviderEvent::ApprovalRequested(record) => record.request_id,
        other => panic!("unexpected event: {other:?}"),
    };
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-a10-stop".to_string(),
            conversation_id,
            turn_id: turn_id.clone(),
        })
        .await;
    assert_eq!(stop, TurnStopReply::Stopped);
    let _ = next_event(&mut events, |event| {
        matches!(
            event,
            ProviderEvent::ApprovalCancelled { request_id: id } if id == &request_id
        )
    })
    .await;
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Interrupted);
    assert!(rig.workers.snapshot().approvals.is_empty());

    let close_log = rig.home.path.join("requests-a10-close.txt");
    let close_log_text = close_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-a10-close",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "full",
                "--close-session",
                "--request-log",
                &close_log_text,
            ]),
        ),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(
        &rig,
        &mut events,
        turn_request(
            "thread-a10-close",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    let request_id = match next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await
    {
        ProviderEvent::ApprovalRequested(record) => record.request_id,
        other => panic!("unexpected event: {other:?}"),
    };
    let worker_id = rig
        .workers
        .snapshot()
        .approvals
        .iter()
        .find(|record| record.request_id == request_id)
        .map(|record| record.worker_id.clone())
        .expect("worker of request");
    assert!(rig.workers.close_worker(&worker_id).await);
    let _ = next_event(&mut events, |event| {
        matches!(
            event,
            ProviderEvent::ApprovalCancelled { request_id: id } if id == &request_id
        )
    })
    .await;
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Cancelled);
    assert!(rig.workers.snapshot().approvals.is_empty());
    assert!(
        !log_lines(&close_log)
            .iter()
            .any(|line| line == "session/close")
    );
    stop_rig(rig).await;
}
