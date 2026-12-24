mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_TYPE_MESSAGE, DeliveryChoice, RunReply,
    START_TURN_ACTION_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_INTERRUPTED,
    THREAD_STATUS_QUEUED,
};

const TEXT_FIELD: &str = "text";
const MAKER_FIELD: &str = "maker";
const ROLE_FIELD: &str = "role";
const CREATED_AT_FIELD: &str = "created_at";
const PID_FILE_NAME: &str = "agent.pid";
const PID_FILE_WAIT: Duration = Duration::from_secs(5);
const PROCESS_EXIT_WAIT: Duration = Duration::from_secs(5);
const PROCESS_POLL: Duration = Duration::from_millis(20);
const STOP_DURING_START_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_DURING_START_HANDSHAKE_MS: &str = "60000";
const STOP_DURING_START_TIME_LIMIT: Duration = Duration::from_secs(30);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_b14_turn_streams_activity_and_ends_without_approval() {
    let rig = start_rig("turn-basic", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-basic.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&["--turn-script", "full", "--request-log", &request_log]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let handle = rig.system.handle();
    let reply = turn_support::send_message(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "Run one turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let RunReply::MessageSent {
        thread_id,
        message_id,
        run_id,
    } = reply
    else {
        panic!("expected MessageSent reply, got {reply:?}");
    };
    assert_eq!(thread_id, "thread-1");
    assert_eq!(message_id, "message-1");
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &run_id, THREAD_STATUS_COMPLETED).await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_COMPLETED);
    assert_eq!(run.provider, raktar_core::LOCAL_PROVIDER_ID);
    assert_eq!(run.model, "default");
    assert!(run.started_at.is_some());
    assert!(run.completed_at.is_some());
    let attempt_id = run.current_attempt.clone().expect("attempt id");
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.attempt_id == attempt_id)
        .expect("attempt row");
    assert_eq!(attempt.status, THREAD_STATUS_COMPLETED);
    assert!(attempt.started_at.is_some());
    assert!(attempt.completed_at.is_some());
    assert!(!attempt.provider_conversation_id.is_empty());
    assert_eq!(projection.thread.status, THREAD_STATUS_COMPLETED);
    assert!(projection.pending_requests.is_empty());
    assert!(rig.workers.snapshot().approvals.is_empty());
    let user = projection
        .items
        .iter()
        .find(|item| item.item_id == "message-1")
        .expect("user message item");
    assert_eq!(user.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(user.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(turn_support::body_text(user, ROLE_FIELD), Some("user"));
    assert_eq!(turn_support::body_text(user, MAKER_FIELD), Some("user"));
    assert_eq!(
        turn_support::body_text(user, TEXT_FIELD),
        Some("Run one turn")
    );
    let assistant_items: Vec<_> = projection
        .items
        .iter()
        .filter(|item| item.item_id != "message-1" && item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE)
        .collect();
    assert!(!assistant_items.is_empty());
    for item in assistant_items {
        assert_eq!(item.status, ACTIVITY_ITEM_STATUS_COMPLETED);
        assert_eq!(turn_support::body_text(item, ROLE_FIELD), Some("assistant"));
        assert_eq!(turn_support::body_text(item, MAKER_FIELD), Some("agent"));
        assert!(turn_support::body_text(item, CREATED_AT_FIELD).is_some());
    }
    let texts: Vec<&str> = projection
        .items
        .iter()
        .filter_map(|item| turn_support::body_text(item, TEXT_FIELD))
        .collect();
    assert!(texts.iter().any(|text| text.contains("Streaming text.")));
    assert!(texts.iter().any(|text| text.contains("Done.")));
    assert!(turn_support::has_log_line(&request_log, "session/prompt"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b16_b17_queued_message_starts_after_the_turn() {
    let rig = start_rig("turn-queue", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-queue.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--prompt-delay-ms",
                "500",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let handle = rig.system.handle();
    let first_run = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "First message",
        DeliveryChoice::Automatic,
    )
    .await;
    let second_run = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        "thread-1",
        "message-2",
        "Queued message",
        DeliveryChoice::Queue,
    )
    .await;
    let queued_projection = turn_support::wait_projection(&rig, "thread-1", |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == second_run && run.status == THREAD_STATUS_QUEUED)
    })
    .await;
    let queued = queued_projection
        .runs
        .iter()
        .find(|run| run.run_id == second_run)
        .expect("queued run");
    let queued_message = queued.queued_message.as_ref().expect("queued message");
    assert_eq!(queued_message.message_id, "message-2");
    assert_eq!(queued_message.text, "Queued message");
    assert_eq!(queued_message.maker, "user");
    assert!(
        queued_projection
            .items
            .iter()
            .all(|item| item.item_id != "message-2")
    );
    turn_support::wait_run_status(&rig, "thread-1", &first_run, THREAD_STATUS_COMPLETED).await;
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &second_run, THREAD_STATUS_COMPLETED).await;
    let first = projection
        .runs
        .iter()
        .find(|run| run.run_id == first_run)
        .expect("first run");
    let second = projection
        .runs
        .iter()
        .find(|run| run.run_id == second_run)
        .expect("second run");
    assert_eq!(first.ordinal, 1);
    assert_eq!(second.ordinal, 2);
    assert!(second.queued_message.is_none());
    let mut items = projection.items.clone();
    items.sort_by_key(|item| item.ordinal);
    let second_message = items
        .iter()
        .find(|item| item.item_id == "message-2")
        .expect("second message item");
    assert_eq!(
        turn_support::body_text(second_message, TEXT_FIELD),
        Some("Queued message")
    );
    let first_items: Vec<_> = projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(first_run.as_str()))
        .collect();
    let second_items: Vec<_> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(second_run.as_str()) && item.item_id != "message-2"
        })
        .collect();
    assert!(!first_items.is_empty());
    assert!(!second_items.is_empty());
    assert!(
        first_items
            .iter()
            .all(|item| item.ordinal < second_message.ordinal)
    );
    assert!(
        second_items
            .iter()
            .all(|item| item.ordinal > second_message.ordinal)
    );
    assert_eq!(items.len(), first_items.len() + 1 + second_items.len());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b26_b127_stop_while_agent_hangs_in_start_ends_the_run_at_once() {
    let mut config = fast_config();
    config.startup_timeout = STOP_DURING_START_TIMEOUT;
    let rig = start_rig("turn-stop-start", config).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-stop.txt");
    let pid_file = rig.home.path.join(PID_FILE_NAME);
    let pid_file_text = pid_file.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--slow-handshake-ms",
                STOP_DURING_START_HANDSHAKE_MS,
                "--pid-file",
                &pid_file_text,
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        "Hang in start",
        DeliveryChoice::Automatic,
    )
    .await;
    let log_path = std::path::PathBuf::from(&request_log);
    wait_log_line(&log_path, "initialize").await;
    let agent_pid = wait_pid_file(&pid_file).await;
    let started = Instant::now();
    let reply = turn_support::stop_thread(&handle, "cmd-stop-1", "thread-1").await;
    assert!(matches!(reply, RunReply::ThreadStopped { run_id: Some(_) }));
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &run_id, THREAD_STATUS_INTERRUPTED).await;
    assert!(started.elapsed() < STOP_DURING_START_TIME_LIMIT);
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    let attempt_id = run.current_attempt.clone().expect("attempt id");
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.attempt_id == attempt_id)
        .expect("attempt row");
    assert_eq!(attempt.status, THREAD_STATUS_INTERRUPTED);
    assert_eq!(attempt.started_at, None);
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
    let action_id = format!("turn-start:{attempt_id}");
    let action = turn_support::wait_action(&rig.home, |action| {
        action.action_id == action_id && action.status == raktar_store::ActionStatus::Cancelled
    })
    .await;
    assert_eq!(action.kind, START_TURN_ACTION_KIND);
    assert_eq!(action.attempt_count, 1);
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    wait_process_ended(agent_pid).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let projection = turn_support::projection_of(&rig, "thread-1")
        .await
        .expect("projection");
    assert_eq!(
        projection
            .runs
            .iter()
            .find(|run| run.run_id == run_id)
            .expect("run row")
            .status,
        THREAD_STATUS_INTERRUPTED
    );
    stop_rig(rig).await;
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + PID_FILE_WAIT;
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the agent pid file"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

async fn wait_process_ended(pid: u32) {
    let deadline = Instant::now() + PROCESS_EXIT_WAIT;
    loop {
        if !process_alive(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the agent process stayed alive after the stop"
        );
        tokio::time::sleep(PROCESS_POLL).await;
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist.exe")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
