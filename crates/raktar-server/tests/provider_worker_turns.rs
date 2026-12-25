mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::time::{Duration, Instant};

use provider_worker_support::*;
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_NOTICE,
    CONVERSATION_LOST_NOTICE_TEXT, DeliveryChoice, LOCAL_PROVIDER_ID, MESSAGE_ROLE_ASSISTANT,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
};
use raktar_messages::{PermissionMode, TurnStartReply, TurnStopReply, TurnStopRequest, WorkStyle};
use raktar_server::provider_worker::{
    ActivityBody, ConversationStatus, ProviderActivityItem, ProviderTurnStatus, WorkerStatus,
};
use raktar_server::thread_parts::ThreadProjection;

const B103_CLOSE_SESSION_TIMEOUT: Duration = Duration::from_secs(60);
const B103_SHUTDOWN_TIME_LIMIT: Duration = Duration::from_secs(30);
const E27_FAILURE_TIME_LIMIT: Duration = Duration::from_secs(30);
const B127_STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const B127_SLOW_HANDSHAKE_MS: &str = "60000";
const B127_STOP_TIME_LIMIT: Duration = Duration::from_secs(30);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e19_load_error_opens_new_conversation_and_keeps_worker_ready() {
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
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/load")
            .count(),
        1
    );
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/new")
            .count(),
        2
    );
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/prompt")
            .count(),
        2
    );
    assert_eq!(counter_lines(&counter), 2);

    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert_eq!(snapshot.workers[1].status, WorkerStatus::Ready);
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/load")
            .count(),
        1
    );
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/new")
            .count(),
        2
    );
    assert_eq!(
        log_lines(&request_log)
            .iter()
            .filter(|line| *line == "session/prompt")
            .count(),
        3
    );
    stop_rig(rig).await;
}

const E19P_THREAD: &str = "thread-e19p";
const E19P_PROJECT: &str = "project-e19p";

// Spec 05 A35, B208, B210, E19.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a35_e19_new_agent_process_under_live_worker_load_error_opens_new_conversation() {
    let rig = start_rig("worker-e19-process", fast_config()).await;
    let log = turn_support::request_log(&rig, "requests-e19p.txt");
    let cnt = turn_support::request_log(&rig, "runs-e19p.txt");
    let p_cnt = turn_support::request_log(&rig, "prompts-e19p.txt");
    let mut argv = args(&["--turn-script", "end-turn", "--exit-on-prompt", "2"]);
    argv.extend(args(&["--prompt-counter", &p_cnt, "--load-session"]));
    argv.extend(args(&["--fail-load", "--request-log", &log]));
    argv.extend(args(&["--run-counter", &cnt]));
    save_agent(&rig, "cmd-e19p", agent_settings(&fake_agent_path(), &argv)).await;
    turn_support::seed_ready(&rig, E19P_PROJECT, E19P_THREAD).await;
    send_e19p(&rig, 1, "First", true).await;
    let (r2, p2) = send_e19p(&rig, 2, "Second", false).await;
    let snap = rig.workers.snapshot();
    assert_eq!(snap.workers[0].status, WorkerStatus::Ready);
    assert_eq!(turn_support::counter_lines(&cnt), 1);
    let worker_id = snap.workers[0].id.clone();
    let (r3, p3) = send_e19p(&rig, 3, "Third", true).await;
    assert_e19p_items(&p2, &r2, &p3, &r3);
    assert_e19p_worker(&rig, &worker_id, &log, &cnt);
    stop_rig(rig).await;
}

async fn send_e19p(rig: &WorkerRig, n: u8, text: &str, ok: bool) -> (String, ThreadProjection) {
    let st = if ok {
        THREAD_STATUS_COMPLETED
    } else {
        THREAD_STATUS_FAILED
    };
    let (cmd, msg) = (format!("cmd-send-{n}"), format!("message-{n}"));
    let h = rig.system.handle();
    let r = turn_support::send_run_id(&h, &cmd, E19P_THREAD, &msg, text, DeliveryChoice::Automatic)
        .await;
    let p = turn_support::wait_run_status(rig, E19P_THREAD, &r, st).await;
    (r, p)
}

fn assert_e19p_items(p2: &ThreadProjection, r2: &str, p3: &ThreadProjection, r3: &str) {
    let bt = turn_support::body_text;
    let err2 = p2.items.iter().any(|i| {
        i.item_type == ACTIVITY_ITEM_TYPE_ERROR
            && i.run_id.as_deref() == Some(r2)
            && bt(i, "tag") == Some("transport-closed")
    });
    let err3 = p3
        .items
        .iter()
        .any(|i| i.item_type == ACTIVITY_ITEM_TYPE_ERROR && i.run_id.as_deref() == Some(r3));
    let done = p3.items.iter().any(|i| {
        i.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
            && i.run_id.as_deref() == Some(r3)
            && bt(i, "role") == Some(MESSAGE_ROLE_ASSISTANT)
            && bt(i, "text").is_some_and(|t| t.contains("Done."))
    });
    let notices: Vec<_> = p3
        .items
        .iter()
        .filter(|i| {
            i.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                && bt(i, "text") == Some(CONVERSATION_LOST_NOTICE_TEXT)
        })
        .collect();
    let msg3 = p3
        .items
        .iter()
        .find(|i| i.item_id == "message-3")
        .expect("message-3");
    assert!(err2 && !err3 && done);
    assert!(notices.len() == 1 && notices[0].run_id.as_deref() == Some(r3));
    assert!(notices[0].ordinal < msg3.ordinal);
}

fn assert_e19p_worker(rig: &WorkerRig, worker_id: &str, log: &str, cnt: &str) {
    let snap = rig.workers.snapshot();
    assert_eq!(
        (snap.workers.len(), snap.workers[0].id.as_str()),
        (1, worker_id)
    );
    assert_eq!(snap.workers[0].status, WorkerStatus::Ready);
    assert_eq!(snap.conversations[0].status, ConversationStatus::Idle);
    assert_eq!(turn_support::counter_lines(cnt), 2);
    let lines = log_lines(Path::new(log));
    let n = |s: &str| lines.iter().filter(|l| l.as_str() == s).count();
    assert_eq!(
        (n("session/load"), n("session/new"), n("session/prompt")),
        (1, 2, 3)
    );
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
    let mut config = fast_config();
    config.close_session_timeout = B103_CLOSE_SESSION_TIMEOUT;
    let mut rig = start_rig("worker-b103", config).await;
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
    assert!(started.elapsed() < B103_SHUTDOWN_TIME_LIMIT);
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
async fn spec05_a39_e6_b129_prompt_error_item_holds_message_and_code_without_data() {
    let rig = start_rig("worker-b132", fast_config()).await;
    let binary = fake_agent_path();
    let data_marker = "prompt-error-data-marker-463";
    let data = format!("{{\"detail\":\"{data_marker}\"}}");
    save_agent(
        &rig,
        "cmd-b132",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "prompt-error",
                "--prompt-error-data",
                data.as_str(),
            ]),
        ),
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
    assert!(!error.message.contains(data_marker));
    assert!(!format!("{error:?}").contains(data_marker));
    assert_prompt_error_activity_item(&items, data_marker);
    stop_rig(rig).await;
}

fn assert_prompt_error_activity_item(items: &[ProviderActivityItem], data_marker: &str) {
    let item = items
        .iter()
        .find(
            |item| matches!(&item.body, ActivityBody::Error { code: Some(code), .. } if code == "-32603"),
        )
        .expect("prompt error activity item");
    let ActivityBody::Error { tag, code, message } = &item.body else {
        panic!("expected error body");
    };
    assert_eq!(tag, "prompt-error");
    assert_eq!(code.as_deref(), Some("-32603"));
    assert_eq!(message, "The scripted prompt failed.");
    assert!(!format!("{item:?}").contains(data_marker));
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
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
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
    let record_path = raktar_server::value_records::value_record_path(
        &rig.home.path,
        LOCAL_PROVIDER_ID,
        "RAKTAR_E27_SECRET",
    );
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
    assert!(started.elapsed() < E27_FAILURE_TIME_LIMIT);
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
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b26_b127_stop_during_a_slow_agent_start_ends_the_turn_with_no_prompt() {
    let mut config = fast_config();
    config.startup_timeout = B127_STARTUP_TIMEOUT;
    let rig = start_rig("worker-b127-start", config).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-b127-start.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-b127-start",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--slow-handshake-ms",
                B127_SLOW_HANDSHAKE_MS,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let reserved = rig
        .workers
        .reserve_conversation("thread-b127-start", "local-acp");
    let request = turn_request(
        "thread-b127-start",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let handle = rig.workers.clone();
    let first_start = tokio::spawn(async move { handle.start_turn(request).await });
    wait_log_line(&request_log, "initialize").await;
    let started = Instant::now();
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: "thread-b127-start".to_string(),
            conversation_id: reserved.id.clone(),
            turn_id: "pending-setup".to_string(),
        })
        .await;
    assert_eq!(stop, TurnStopReply::Stopped);
    assert!(started.elapsed() < B127_STOP_TIME_LIMIT);
    match first_start.await.expect("start task") {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "interrupted"),
        other => panic!("stopped slow start must fail: {other:?}"),
    }
    assert!(
        !log_lines(&request_log)
            .iter()
            .any(|line| line == "session/prompt")
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b26_b127_close_during_a_slow_agent_start_ends_the_start_with_no_prompt() {
    let mut config = fast_config();
    config.startup_timeout = B127_STARTUP_TIMEOUT;
    let rig = start_rig("worker-b127-close", config).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-b127-close.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-b127-close-slow",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--slow-handshake-ms",
                B127_SLOW_HANDSHAKE_MS,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-b127-close",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let handle = rig.workers.clone();
    let first_start = tokio::spawn(async move { handle.start_turn(request).await });
    wait_log_line(&request_log, "initialize").await;
    let started = Instant::now();
    assert!(
        rig.workers
            .close_worker_for_thread("thread-b127-close")
            .await
    );
    assert!(started.elapsed() < B127_STOP_TIME_LIMIT);
    match first_start.await.expect("start task") {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "worker-closed"),
        other => panic!("closed slow start must fail: {other:?}"),
    }
    assert!(
        !log_lines(&request_log)
            .iter()
            .any(|line| line == "session/prompt")
    );
    stop_rig(rig).await;
}
