mod common;
mod provider_worker_support;

use std::time::Duration;

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, log_lines, save_agent, simple_turn,
    start_rig, stop_rig, turn_request,
};
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;

const THREAD_ID: &str = "thread-load-step";
const OLD_SESSION: &str = "old-session";

fn request(rig: &provider_worker_support::WorkerRig) -> raktar_messages::TurnStartRequest {
    turn_request(
        THREAD_ID,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a79_new_worker_load_exit_names_conversation_open() {
    let rig = start_rig("load-step-open", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-load-step-open.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-load-step-open-first",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                OLD_SESSION,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let (status, error, _) = simple_turn(&rig, request(&rig)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);
    save_agent(
        &rig,
        "cmd-load-step-open-fail",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--exit-on-load",
                "--session-id",
                "new-session",
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let (status, error, _) = simple_turn(&rig, request(&rig)).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    let error = error.expect("failure item");
    assert_eq!(error.tag, "conversation-open-failed");
    assert!(error.message.contains("open"), "reason: {}", error.message);
    let lines = log_lines(&request_log);
    assert!(
        lines
            .iter()
            .any(|line| line == "session/load id=old-session")
    );
    assert!(!lines.iter().any(|line| line == "session/new"));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a79_live_worker_load_exit_names_conversation_resume() {
    let rig = start_rig("load-step-resume", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig.home.path.join("requests-load-step-resume.txt");
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        &rig,
        "cmd-load-step-resume",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "answer-then-exit",
                "--load-session",
                "--exit-on-load",
                "--session-id",
                OLD_SESSION,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
    let (status, error, _) = simple_turn(&rig, request(&rig)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (status, error, _) = simple_turn(&rig, request(&rig)).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    let error = error.expect("failure item");
    assert_eq!(error.tag, "conversation-resume-failed");
    assert!(
        error.message.contains("resume"),
        "reason: {}",
        error.message
    );
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    let lines = log_lines(&request_log);
    assert!(
        lines
            .iter()
            .any(|line| line == "session/load id=old-session")
    );
    assert_eq!(
        lines.iter().filter(|line| *line == "session/new").count(),
        1
    );
    stop_rig(rig).await;
}
