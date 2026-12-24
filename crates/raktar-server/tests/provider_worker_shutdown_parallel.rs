mod common;
mod provider_worker_support;

use std::path::PathBuf;
use std::time::Duration;

use provider_worker_support::*;
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::{ProviderTurnStatus, WorkerStatus};

struct CloseCase {
    thread_id: &'static str,
    arrived: PathBuf,
    wait_for: PathBuf,
    replied: PathBuf,
    request_log: PathBuf,
}

async fn start_close_worker(rig: &WorkerRig, case: &CloseCase) {
    let arrived = case.arrived.to_string_lossy().into_owned();
    let wait_for = case.wait_for.to_string_lossy().into_owned();
    let replied = case.replied.to_string_lossy().into_owned();
    let request_log = case.request_log.to_string_lossy().into_owned();
    save_agent(
        rig,
        &format!("cmd-{}", case.thread_id),
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--close-session",
                "--close-arrived-file",
                &arrived,
                "--close-wait-for",
                &wait_for,
                "--close-replied-file",
                &replied,
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    let (status, error, _) = simple_turn(
        rig,
        turn_request(
            case.thread_id,
            &rig.workspace,
            PermissionMode::AskFirst,
            WorkStyle::Normal,
        ),
    )
    .await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A27 and B103. Two slow closes run together, so both get the close before either reply.
async fn spec05_a27_b103_two_slow_closes_run_together() {
    let mut config = fast_config();
    config.close_session_timeout = Duration::from_secs(2);
    let mut rig = start_rig("worker-close-parallel", config).await;
    let arrived_a = rig.home.path.join("close-a.arrived");
    let arrived_b = rig.home.path.join("close-b.arrived");
    let replied_a = rig.home.path.join("close-a.replied");
    let replied_b = rig.home.path.join("close-b.replied");
    let log_a = rig.home.path.join("requests-close-a.txt");
    let log_b = rig.home.path.join("requests-close-b.txt");
    let case_a = CloseCase {
        thread_id: "thread-close-a",
        arrived: arrived_a.clone(),
        wait_for: arrived_b.clone(),
        replied: replied_a.clone(),
        request_log: log_a.clone(),
    };
    let case_b = CloseCase {
        thread_id: "thread-close-b",
        arrived: arrived_b.clone(),
        wait_for: arrived_a,
        replied: replied_b.clone(),
        request_log: log_b.clone(),
    };
    start_close_worker(&rig, &case_a).await;
    start_close_worker(&rig, &case_b).await;
    let handle = rig.workers.clone();
    rig.system.shutdown().await;
    assert!(
        replied_a.is_file(),
        "first close gave no reply before the second close"
    );
    assert!(
        replied_b.is_file(),
        "second close gave no reply before the first close"
    );
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.workers.len(), 2);
    assert!(
        snapshot
            .workers
            .iter()
            .all(|worker| worker.status == WorkerStatus::Stopped)
    );
    for log in [&log_a, &log_b] {
        let lines = log_lines(log);
        assert_eq!(lines.last().map(String::as_str), Some("session/close"));
    }
}
