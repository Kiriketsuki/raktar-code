mod common;
mod provider_worker_support;

use std::time::{Duration, Instant};

use provider_worker_support::*;
use raktar_core::RequestKind;
use raktar_messages::{PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::provider_worker::{
    ApprovalStatus, ConversationStatus, ProviderEvent, ProviderTurnStatus, WorkerStatus,
};

const A3_STARTUP_TIMEOUT: Duration = Duration::from_millis(800);
const A3_SLOW_HANDSHAKE_MS: &str = "60000";
const A3_STARTUP_TIME_LIMIT: Duration = Duration::from_secs(30);
const A3_INPUT_TIME_LIMIT: Duration = Duration::from_secs(30);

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
    config.startup_timeout = A3_STARTUP_TIMEOUT;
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
    // Spec 05 B206: saving a new program closes the earlier live worker.
    assert!(
        snapshot
            .workers
            .iter()
            .any(|worker| worker.id == worker_id && worker.status == WorkerStatus::Stopped)
    );

    save_agent(
        &rig,
        "cmd-a3-slow",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--slow-handshake-ms",
                A3_SLOW_HANDSHAKE_MS,
            ]),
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
    assert!(started.elapsed() < A3_STARTUP_TIME_LIMIT);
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
    assert!(started.elapsed() < A3_INPUT_TIME_LIMIT);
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
    let _ = next_event(&mut events, |event| {
        matches!(
            event,
            ProviderEvent::ApprovalCancelled { request_id: id } if id == &request_id
        )
    })
    .await;
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    assert_eq!(
        error.as_ref().map(|item| item.tag.as_str()),
        Some("transport-closed")
    );
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    assert!(snapshot.approvals.is_empty());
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

async fn wait_completed_turn(
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    expected_ordinal: u64,
) {
    let changed = next_event(events, |event| {
        matches!(
            event,
            ProviderEvent::TurnChanged(record)
                if record.id == turn_id && record.status == ProviderTurnStatus::Completed
        )
    })
    .await;
    match changed {
        ProviderEvent::TurnChanged(record) => assert_eq!(record.ordinal, expected_ordinal),
        other => panic!("unexpected event: {other:?}"),
    }
    let (status, _, _) = wait_turn_end(events, turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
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
    wait_completed_turn(&mut events, &turn_id, 1).await;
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
    assert!(snapshot.turns.is_empty());

    let (second_turn_id, _) = start_accepted(&rig, &mut events, request.clone()).await;
    wait_completed_turn(&mut events, &second_turn_id, 2).await;
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, first_worker);
    assert!(snapshot.turns.is_empty());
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
async fn b16_b208_reactivation_without_load_or_resume_opens_new_conversation() {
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
    let (status, error, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    let conversation_id = snapshot.conversations[0].id.clone();
    let worker_id = snapshot.workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);

    let (status, error, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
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
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    let lines = log_lines(&request_log);
    assert_eq!(lines.iter().filter(|line| *line == "initialize").count(), 2);
    assert_eq!(
        lines.iter().filter(|line| *line == "session/new").count(),
        2
    );
    assert_eq!(
        lines.iter().filter(|line| *line == "session/load").count(),
        0
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "session/prompt")
            .count(),
        2
    );

    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    let lines = log_lines(&request_log);
    assert_eq!(lines.iter().filter(|line| *line == "initialize").count(), 2);
    assert_eq!(
        lines.iter().filter(|line| *line == "session/new").count(),
        2
    );
    assert_eq!(
        lines.iter().filter(|line| *line == "session/load").count(),
        0
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| *line == "session/prompt")
            .count(),
        3
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f5_provider_ids_are_uuids_and_do_not_repeat_across_systems() {
    let first = start_rig("worker-ids-one", fast_config()).await;
    let second = start_rig("worker-ids-two", fast_config()).await;
    let binary = fake_agent_path();
    let mut turn_ids = Vec::new();
    for (index, rig) in [&first, &second].into_iter().enumerate() {
        save_agent(
            rig,
            &format!("cmd-ids-{index}"),
            agent_settings(&binary, &args(&["--turn-script", "end-turn"])),
        )
        .await;
        let request = turn_request(
            &format!("thread-ids-{index}"),
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        );
        let mut events = rig.workers.subscribe();
        let (turn_id, _) = start_accepted(rig, &mut events, request).await;
        let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
        assert_eq!(status, ProviderTurnStatus::Completed);
        assert!(error.is_none());
        turn_ids.push(turn_id);
    }
    let first_snapshot = first.workers.snapshot();
    let second_snapshot = second.workers.snapshot();
    for (snapshot, turn_id) in [
        (&first_snapshot, &turn_ids[0]),
        (&second_snapshot, &turn_ids[1]),
    ] {
        assert!(uuid::Uuid::parse_str(&snapshot.workers[0].id).is_ok());
        assert!(uuid::Uuid::parse_str(&snapshot.conversations[0].id).is_ok());
        assert!(uuid::Uuid::parse_str(turn_id).is_ok());
        assert!(snapshot.turns.is_empty());
    }
    assert_ne!(first_snapshot.workers[0].id, second_snapshot.workers[0].id);
    assert_ne!(
        first_snapshot.conversations[0].id,
        second_snapshot.conversations[0].id
    );
    assert_ne!(turn_ids[0], turn_ids[1]);
    stop_rig(first).await;
    stop_rig(second).await;
}
