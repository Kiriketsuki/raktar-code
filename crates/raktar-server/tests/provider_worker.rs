mod common;
mod provider_worker_support;

use std::time::{Duration, Instant};

use provider_worker_support::*;
use raktar_core::{LOCAL_PROVIDER_ID, RequestKind};
use raktar_messages::{
    ApprovalDecision, FailureItem, PermissionMode, RequestAnswer, RequestAnswerReply,
    TurnStartReply, TurnStartRequest, TurnStopReply, TurnStopRequest, WorkStyle,
};
use raktar_server::provider_worker::{
    ActivityBody, ApprovalStatus, ConversationStatus, ProviderActivityItem, ProviderEvent,
    ProviderTurnStatus, WorkerStatus,
};

async fn start_accepted(
    rig: &WorkerRig,
    _events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    request: TurnStartRequest,
) -> (String, String) {
    match rig.workers.start_turn(request).await {
        TurnStartReply::Accepted {
            turn_id,
            conversation_id,
        } => (turn_id, conversation_id),
        TurnStartReply::Failed { error } => panic!("turn start failed: {error:?}"),
    }
}

async fn simple_turn(
    rig: &WorkerRig,
    request: TurnStartRequest,
) -> (
    ProviderTurnStatus,
    Option<FailureItem>,
    Vec<ProviderActivityItem>,
) {
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    wait_turn_end(&mut events, &turn_id).await
}

fn activity_texts(items: &[ProviderActivityItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ActivityBody::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn has_text(items: &[ProviderActivityItem], needle: &str) -> bool {
    activity_texts(items)
        .iter()
        .any(|text| text.contains(needle))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a1_b1_b2_e1_known_provider_overrides_environment_and_unknown_provider_fails() {
    let rig = start_rig("worker-a1", fast_config()).await;
    let binary = fake_agent_path();
    let mut settings = agent_settings(
        &binary,
        &args(&[
            "--turn-script",
            "end-turn",
            "--require-env",
            "RAKTAR_TEST_VAR=present",
        ]),
    );
    settings.environment = vec![env_var("RAKTAR_TEST_VAR", "present", true)];
    save_agent(&rig, "cmd-a1", settings).await;
    let request = turn_request(
        "thread-a1",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, items) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(has_text(&items, "Done."));
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    assert_eq!(snapshot.workers[0].configured_provider, "local-acp");
    assert_eq!(snapshot.workers[0].driver, "acp");

    let unknown = TurnStartRequest {
        configured_provider: "missing-provider".to_string(),
        ..turn_request(
            "thread-a1-unknown",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        )
    };
    match rig.workers.start_turn(unknown).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "unknown-provider");
            assert!(error.code.is_none());
        }
        other => panic!("unknown provider must fail: {other:?}"),
    }
    assert_eq!(rig.workers.snapshot().workers.len(), 1);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a3_b6_b7_b8_b9_e2_e3_open_worker_reuse_missing_program_and_slow_handshake() {
    let mut config = fast_config();
    config.startup_timeout = Duration::from_millis(800);
    let rig = start_rig("worker-a3", config).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-a3-good",
        agent_settings(
            &binary,
            &args(&["--turn-script", "end-turn", "--run-counter", &counter_text]),
        ),
    )
    .await;
    let first = turn_request(
        "thread-a3",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(&rig, first.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    let worker_id = snapshot.workers[0].id.clone();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    let (status, error, _) = simple_turn(&rig, first).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    assert_eq!(counter_lines(&counter), 1);

    let missing = rig.workspace.join("missing-agent.exe");
    save_agent(&rig, "cmd-a3-missing", agent_settings(&missing, &args(&[]))).await;
    let missing_request = turn_request(
        "thread-a3-missing",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    match rig.workers.start_turn(missing_request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "agent-start-failed"),
        other => panic!("missing program must fail: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    assert!(
        snapshot
            .workers
            .iter()
            .any(|worker| worker.status == WorkerStatus::Error && worker.last_error.is_some())
    );
    assert!(
        snapshot
            .workers
            .iter()
            .any(|worker| worker.id == worker_id && worker.status == WorkerStatus::Ready)
    );

    save_agent(
        &rig,
        "cmd-a3-slow",
        agent_settings(
            &binary,
            &args(&["--turn-script", "end-turn", "--slow-handshake-ms", "4000"]),
        ),
    )
    .await;
    let started = Instant::now();
    let slow_request = turn_request(
        "thread-a3-slow",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    match rig.workers.start_turn(slow_request).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "startup-timeout");
            assert!(!error.message.is_empty());
        }
        other => panic!("slow handshake must fail: {other:?}"),
    }
    assert!(started.elapsed() < Duration::from_secs(3));
    let snapshot = rig.workers.snapshot();
    assert!(snapshot.workers.iter().any(|worker| {
        worker.status == WorkerStatus::Error
            && worker
                .last_error
                .as_deref()
                .is_some_and(|message| message.contains("initialize"))
    }));

    let missing_folder = rig.workspace.join("no-such-folder");
    let started = Instant::now();
    let folder_request = turn_request(
        "thread-a3-folder",
        &missing_folder,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    match rig.workers.start_turn(folder_request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "invalid-folder"),
        other => panic!("missing folder must fail: {other:?}"),
    }
    assert!(started.elapsed() < Duration::from_secs(1));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_b10_b11_b12_e4_refuse_second_thread_exit_mid_turn_cancels_request() {
    let rig = start_rig("worker-a4", fast_config()).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs-a4.txt");
    let prompt_counter = rig.home.path.join("prompts-a4.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let prompt_text = prompt_counter.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-a4",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "exit-permission",
                "--exit-on-prompt",
                "1",
                "--prompt-counter",
                &prompt_text,
                "--load-session",
                "--run-counter",
                &counter_text,
            ]),
        ),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-a4",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, conversation_id) = start_accepted(&rig, &mut events, request.clone()).await;
    let approval = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let request_id = match approval {
        ProviderEvent::ApprovalRequested(record) => {
            assert_eq!(record.kind, RequestKind::Command);
            assert_eq!(record.status, ApprovalStatus::Pending);
            record.request_id
        }
        other => panic!("unexpected event: {other:?}"),
    };
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    assert_eq!(
        error.as_ref().map(|item| item.tag.as_str()),
        Some("transport-closed")
    );
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    let record = snapshot
        .approvals
        .iter()
        .find(|record| record.request_id == request_id)
        .expect("approval record");
    assert_eq!(record.status, ApprovalStatus::Cancelled);
    let conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert_eq!(conversation.status, ConversationStatus::Idle);
    assert_eq!(
        conversation.native_conversation_id.as_deref(),
        Some("scripted-session")
    );

    let second = turn_request(
        "thread-a4",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(&rig, second).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    assert_eq!(counter_lines(&counter), 2);

    // B10: one live worker refuses a second thread.
    let other_thread = TurnStartRequest {
        thread_id: "thread-a4-other".to_string(),
        ..turn_request(
            "thread-a4-other",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        )
    };
    match rig
        .workers
        .start_turn_on_worker_for_test(&worker_id, other_thread)
        .await
    {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "worker-thread-conflict"),
        other => panic!("second thread must be refused: {other:?}"),
    }
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_b13_b14_b15_b16_b17_conversation_reuse_reactivation_and_states() {
    let rig = start_rig("worker-a5", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-a5.txt");
    let counter = rig.home.path.join("runs-a5.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let counter_text = counter.to_string_lossy().into_owned();
    let settings = agent_settings(
        &binary,
        &args(&[
            "--turn-script",
            "end-turn",
            "--prompt-delay-ms",
            "200",
            "--load-session",
            "--resume-session",
            "--request-log",
            &log_text,
            "--run-counter",
            &counter_text,
        ]),
    );
    save_agent(&rig, "cmd-a5", settings).await;
    let reserved = rig.workers.reserve_conversation("thread-a5", "local-acp");
    assert_eq!(reserved.status, ConversationStatus::Reserved);
    assert!(reserved.worker_id.is_none());
    assert!(reserved.native_conversation_id.is_none());

    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-a5",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, conversation_id) = start_accepted(&rig, &mut events, request.clone()).await;
    let snapshot = wait_snapshot(&rig, |snapshot| {
        snapshot
            .conversations
            .iter()
            .any(|conversation| conversation.status == ConversationStatus::Active)
    })
    .await;
    let lazy_conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert_eq!(lazy_conversation.status, ConversationStatus::Active);
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let snapshot = rig.workers.snapshot();
    let conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert_eq!(conversation.status, ConversationStatus::Idle);
    assert_eq!(
        conversation.native_conversation_id.as_deref(),
        Some("scripted-session")
    );
    let first_worker = snapshot.workers[0].id.clone();
    assert_eq!(snapshot.turns.len(), 1);
    assert_eq!(snapshot.turns[0].ordinal, 1);

    let (status, _, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, first_worker);
    assert_eq!(snapshot.turns[0].ordinal, 1);
    assert_eq!(snapshot.turns[1].ordinal, 2);
    let lines = log_lines(&request_log);
    assert_eq!(
        lines.iter().filter(|line| *line == "session/new").count(),
        1
    );
    assert!(!lines.iter().any(|line| line == "session/load"));
    assert_eq!(counter_lines(&counter), 1);

    assert!(rig.workers.close_worker(&first_worker).await);
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Stopped);
    let conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert!(conversation.worker_id.is_none());
    assert_eq!(conversation.status, ConversationStatus::Idle);

    let (status, _, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert_ne!(snapshot.workers[1].id, first_worker);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    assert_eq!(counter_lines(&counter), 2);
    let lines = log_lines(&request_log);
    assert_eq!(
        lines.iter().filter(|line| *line == "session/new").count(),
        1
    );
    assert_eq!(
        lines.iter().filter(|line| *line == "session/load").count(),
        1
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "session/resume")
            .count(),
        0
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b16_reactivation_without_load_or_resume_fails_and_moves_conversation_to_error() {
    let rig = start_rig("worker-b16", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-b16.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-b16",
        agent_settings(
            &binary,
            &args(&["--turn-script", "end-turn", "--request-log", &log_text]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-b16",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, _, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let snapshot = rig.workers.snapshot();
    let conversation_id = snapshot.conversations[0].id.clone();
    let worker_id = snapshot.workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);

    match rig.workers.start_turn(request.clone()).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "reactivation-unsupported")
        }
        other => panic!("reactivation must fail: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    let conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert_eq!(conversation.status, ConversationStatus::Error);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    let lines = log_lines(&request_log);
    assert_eq!(lines.iter().filter(|line| *line == "initialize").count(), 2);

    // The next turn tries the reactivation again on the live worker.
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "reactivation-unsupported")
        }
        other => panic!("second reactivation must fail: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    let lines = log_lines(&request_log);
    assert_eq!(lines.iter().filter(|line| *line == "initialize").count(), 2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e19_load_error_fails_turn_keeps_worker_ready_and_retries() {
    let rig = start_rig("worker-e19", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-e19.txt");
    let counter = rig.home.path.join("runs-e19.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let counter_text = counter.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-e19",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--fail-load",
                "--request-log",
                &log_text,
                "--run-counter",
                &counter_text,
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-e19",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, _, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let snapshot = rig.workers.snapshot();
    let conversation_id = snapshot.conversations[0].id.clone();
    let worker_id = snapshot.workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);

    match rig.workers.start_turn(request.clone()).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "protocol-error"),
        other => panic!("load error must fail turn: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    let conversation = snapshot
        .conversations
        .iter()
        .find(|conversation| conversation.id == conversation_id)
        .expect("conversation");
    assert_eq!(conversation.status, ConversationStatus::Error);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/load")
            .count(),
        1
    );
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "protocol-error"),
        other => panic!("second load error must fail turn: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/load")
            .count(),
        2
    );
    assert_eq!(counter_lines(&counter), 2);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e19_new_agent_process_under_live_worker_loads_and_fails() {
    let rig = start_rig("worker-e19-process", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-e19p.txt");
    let counter = rig.home.path.join("runs-e19p.txt");
    let prompt_counter = rig.home.path.join("prompts-e19p.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    let counter_text = counter.to_string_lossy().into_owned();
    let prompt_text = prompt_counter.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-e19p",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--exit-on-prompt",
                "2",
                "--prompt-counter",
                &prompt_text,
                "--load-session",
                "--fail-load",
                "--request-log",
                &log_text,
                "--run-counter",
                &counter_text,
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-e19p",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, _, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    let (status, error, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    assert_eq!(
        error.as_ref().map(|item| item.tag.as_str()),
        Some("transport-closed")
    );
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    let worker_id = snapshot.workers[0].id.clone();
    assert_eq!(counter_lines(&counter), 1);

    match rig.workers.start_turn(request.clone()).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "protocol-error"),
        other => panic!("process load error must fail turn: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    assert_eq!(counter_lines(&counter), 2);
    assert_eq!(snapshot.conversations[0].status, ConversationStatus::Error);
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "protocol-error"),
        other => panic!("second process load error must fail turn: {other:?}"),
    }
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/load")
            .count(),
        2
    );
    stop_rig(rig).await;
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
    let mut answered = false;
    let mut items = Vec::new();
    let (status, error) = loop {
        match next_event(&mut events, |event| {
            matches!(
                event,
                ProviderEvent::Activity { .. }
                    | ProviderEvent::ApprovalRequested(_)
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
                assert_eq!(record.prompt, "Run scripted tool");
                let reply = rig
                    .workers
                    .answer_request(RequestAnswer {
                        request_id: record.request_id,
                        decision: ApprovalDecision::Approve,
                    })
                    .await;
                assert_eq!(reply, RequestAnswerReply::Answered);
                answered = true;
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
    assert!(answered);
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let texts = activity_texts(&items);
    assert!(texts.iter().any(|text| text == "Stream"));
    assert!(texts.iter().any(|text| text == "Streaming text."));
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
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.approvals.len(), 1);
    assert_eq!(snapshot.approvals[0].status, ApprovalStatus::Resolved);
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
    let (status, error, items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed, "case {index}");
    assert!(error.is_none(), "case {index}");
    assert!(
        has_text(&items, case.expected),
        "case {index} expected {:?} in {:?}",
        case.expected,
        activity_texts(&items)
    );
    let snapshot = rig.workers.snapshot();
    if let Some(request_id) = pending_id {
        let record = snapshot
            .approvals
            .iter()
            .find(|record| record.request_id == request_id)
            .expect("approval record");
        assert_eq!(record.status, ApprovalStatus::Resolved, "case {index}");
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
            answer: None,
            expected: "Permission choice: allow-once",
            expected_kind: RequestKind::Command,
            expect_pending: false,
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
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Interrupted);
    let snapshot = rig.workers.snapshot();
    let record = snapshot
        .approvals
        .iter()
        .find(|record| record.request_id == request_id)
        .expect("approval record");
    assert_eq!(record.status, ApprovalStatus::Cancelled);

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
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Cancelled);
    let snapshot = rig.workers.snapshot();
    let record = snapshot
        .approvals
        .iter()
        .find(|record| record.request_id == request_id)
        .expect("approval record");
    assert_eq!(record.status, ApprovalStatus::Cancelled);
    assert!(
        !log_lines(&close_log)
            .iter()
            .any(|line| line == "session/close")
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b101_e5_unconfirmed_stop_times_out_keeps_turn_open_and_process_alive() {
    let mut config = fast_config();
    config.stop_confirmation_timeout = Duration::from_millis(150);
    let rig = start_rig("worker-b101", config).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-b101",
        agent_settings(
            &binary,
            &args(&["--turn-script", "wait-cancel", "--ignore-cancel"]),
        ),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let (turn_id, conversation_id) = start_accepted(
        &rig,
        &mut events,
        turn_request(
            "thread-b101",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    let _ = next_event(&mut events, |event| {
        activity_text(event).is_some_and(|text| text.contains("Working."))
    })
    .await;
    let started = Instant::now();
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-b101".to_string(),
            conversation_id,
            turn_id: turn_id.clone(),
        })
        .await;
    match stop {
        TurnStopReply::Failed { error } => assert_eq!(error.tag, "stop-timeout"),
        other => panic!("unconfirmed stop must time out: {other:?}"),
    }
    assert!(started.elapsed() >= Duration::from_millis(140));
    tokio::time::sleep(Duration::from_millis(120)).await;
    let snapshot = rig.workers.snapshot();
    let turn = snapshot
        .turns
        .iter()
        .find(|turn| turn.id == turn_id)
        .expect("turn record");
    assert_eq!(turn.status, ProviderTurnStatus::Running);
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b146_line_before_exit_answers_prompt_and_next_turn_starts_new_process() {
    let rig = start_rig("worker-b146", fast_config()).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs-b146.txt");
    let request_log = rig.home.path.join("requests-b146.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-b146",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "answer-then-exit",
                "--load-session",
                "--run-counter",
                &counter_text,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-b146",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, items) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(has_text(&items, "Done before exit."));
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    assert_eq!(counter_lines(&counter), 2);
    let lines = log_lines(&request_log);
    assert_eq!(lines.iter().filter(|line| *line == "initialize").count(), 2);
    assert_eq!(
        lines.iter().filter(|line| *line == "session/load").count(),
        1
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b103_shutdown_closes_all_workers_and_advertised_session_close_runs() {
    let mut rig = start_rig("worker-b103", fast_config()).await;
    let binary = fake_agent_path();
    let request_logs = [
        rig.home.path.join("requests-b103-one.txt"),
        rig.home.path.join("requests-b103-two.txt"),
    ];
    for (index, thread_id) in ["thread-b103-one", "thread-b103-two"]
        .into_iter()
        .enumerate()
    {
        let log_text = request_logs[index].to_string_lossy().into_owned();
        save_agent(
            &rig,
            &format!("cmd-b103-{index}"),
            agent_settings(
                &binary,
                &args(&[
                    "--turn-script",
                    "end-turn",
                    "--close-session",
                    "--request-log",
                    &log_text,
                ]),
            ),
        )
        .await;
        let (status, _, _) = simple_turn(
            &rig,
            turn_request(
                thread_id,
                &rig.workspace,
                PermissionMode::AskFirst,
                WorkStyle::Normal,
            ),
        )
        .await;
        assert_eq!(status, ProviderTurnStatus::Completed);
    }
    let handle = rig.workers.clone();
    let started = Instant::now();
    rig.system.shutdown().await;
    assert!(started.elapsed() < Duration::from_secs(4));
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert!(
        snapshot
            .workers
            .iter()
            .all(|worker| worker.status == WorkerStatus::Stopped)
    );
    for request_log in &request_logs {
        assert_eq!(
            log_lines(request_log),
            args(&[
                "initialize",
                "session/new",
                "session/prompt",
                "session/close"
            ])
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b132_prompt_error_item_holds_cleaned_message_and_code_without_data() {
    let rig = start_rig("worker-b132", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-b132",
        agent_settings(&binary, &args(&["--turn-script", "prompt-error"])),
    )
    .await;
    let (status, error, items) = simple_turn(
        &rig,
        turn_request(
            "thread-b132",
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    let error = error.expect("failure item");
    assert_eq!(error.tag, "prompt-error");
    assert_eq!(error.code.as_deref(), Some("-32603"));
    assert_eq!(error.message, "The scripted prompt failed.");
    assert!(items
        .iter()
        .any(|item| matches!(&item.body, ActivityBody::Error { code: Some(code), .. } if code == "-32603")));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e20_a38_refused_model_call_fails_with_model_error_and_no_prompt() {
    let rig = start_rig("worker-e20", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-e20.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-e20",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--models",
                "b=Beta,a=Alpha",
                "--fail-set-config",
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let mut request = turn_request(
        "thread-e20",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.model = "a".to_string();
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "model-not-advertised");
            assert!(error.message.contains('a'));
            assert!(error.message.contains("another model"));
        }
        other => panic!("refused model call must fail: {other:?}"),
    }
    let lines = log_lines(&request_log);
    assert!(lines.iter().any(|line| line == "session/set_config_option"));
    assert!(!lines.iter().any(|line| line == "session/prompt"));
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e27_b190_unreadable_value_record_fails_before_agent_and_retries_after_repair() {
    let rig = start_rig("worker-e27", fast_config()).await;
    let binary = fake_agent_path();
    let counter = rig.home.path.join("runs-e27.txt");
    let counter_text = counter.to_string_lossy().into_owned();
    let secret = "secret-e27-value";
    let expected_env = format!("RAKTAR_E27_SECRET={secret}");
    let mut settings = agent_settings(
        &binary,
        &args(&[
            "--turn-script",
            "end-turn",
            "--require-env",
            &expected_env,
            "--run-counter",
            &counter_text,
        ]),
    );
    settings.environment = vec![env_var("RAKTAR_E27_SECRET", secret, true)];
    save_agent(&rig, "cmd-e27", settings).await;
    let record_path =
        raktar_server::value_records::value_record_path(&rig.home.path, LOCAL_PROVIDER_ID, "RAKTAR_E27_SECRET");
    std::fs::write(&record_path, [0xff, 0xfe]).expect("corrupt value record");

    let request = turn_request(
        "thread-e27",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let started = Instant::now();
    match rig.workers.start_turn(request.clone()).await {
        TurnStartReply::Failed { error } => {
            assert_eq!(error.tag, "provider-unavailable");
            assert!(error.message.contains("RAKTAR_E27_SECRET"));
            assert!(!error.message.contains(secret));
            let home_text = rig.home.path.to_string_lossy();
            assert!(!error.message.contains(home_text.as_ref()));
            assert!(!error.message.contains("UTF"));
        }
        other => panic!("unreadable value record must fail the turn: {other:?}"),
    }
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(counter_lines(&counter), 0);
    let snapshot = rig.workers.snapshot();
    assert!(snapshot.workers.is_empty());
    assert!(snapshot.turns.is_empty());

    std::fs::write(&record_path, secret.as_bytes()).expect("repair value record");
    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert_eq!(counter_lines(&counter), 1);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e9_second_turn_on_active_conversation_fails() {
    let rig = start_rig("worker-e9", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-e9",
        agent_settings(&binary, &args(&["--turn-script", "wait-cancel"])),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-e9",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request.clone()).await;
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "turn-already-active"),
        other => panic!("second turn must fail: {other:?}"),
    }
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-e9".to_string(),
            conversation_id: rig.workers.snapshot().conversations[0].id.clone(),
            turn_id: turn_id.clone(),
        })
        .await;
    assert_eq!(stop, TurnStopReply::Stopped);
    let (status, _, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Interrupted);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b126_b127_stop_during_a_setup_call_ends_the_start_and_next_turn_retries_setup() {
    let rig = start_rig("worker-b127", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-b127.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-b127",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--models",
                "b=Beta,a=Alpha",
                "--hang-first-set-config",
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let reserved = rig.workers.reserve_conversation("thread-b127", "local-acp");
    let mut request = turn_request(
        "thread-b127",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.model = "a".to_string();
    let handle = rig.workers.clone();
    let first_request = request.clone();
    let first_start = tokio::spawn(async move { handle.start_turn(first_request).await });
    wait_log_line(&request_log, "session/set_config_option").await;
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-b127".to_string(),
            conversation_id: reserved.id.clone(),
            turn_id: "pending-setup".to_string(),
        })
        .await;
    assert_eq!(stop, TurnStopReply::Stopped);
    match first_start.await.expect("start task") {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "interrupted"),
        other => panic!("stopped start must fail: {other:?}"),
    }
    assert!(
        !log_lines(&request_log)
            .iter()
            .any(|line| line == "session/prompt")
    );

    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let lines = log_lines(&request_log);
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "session/set_config_option")
            .count(),
        2
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "session/prompt")
            .count(),
        1
    );
    stop_rig(rig).await;
}
