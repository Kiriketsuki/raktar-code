mod common;
mod provider_worker_support;

use std::path::Path;
use std::time::Duration;

use provider_worker_support::*;
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::{ProviderTurnStatus, WorkerStatus};

const CLOSE_WORKER_COUNT: &str = "2";
const EXPECTED_CLOSE_COUNT: usize = 2;

async fn save_parallel_close_agent(
    rig: &WorkerRig,
    arrived: &Path,
    replied: &Path,
    request_log: &Path,
) {
    let arrived_text = arrived.to_string_lossy().into_owned();
    let replied_text = replied.to_string_lossy().into_owned();
    let log_text = request_log.to_string_lossy().into_owned();
    save_agent(
        rig,
        "cmd-close-parallel",
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--close-session",
                "--close-arrived-file",
                &arrived_text,
                "--close-wait-for",
                &arrived_text,
                "--close-wait-count",
                CLOSE_WORKER_COUNT,
                "--close-replied-file",
                &replied_text,
                "--request-log",
                &log_text,
            ]),
        ),
    )
    .await;
}

async fn start_close_worker(rig: &WorkerRig, thread_id: &str) {
    let (status, error, _) = simple_turn(
        rig,
        turn_request(
            thread_id,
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
    let arrived = rig.home.path.join("close.arrived");
    let replied = rig.home.path.join("close.replied");
    let request_log = rig.home.path.join("requests-close.txt");
    save_parallel_close_agent(&rig, &arrived, &replied, &request_log).await;
    start_close_worker(&rig, "thread-close-a").await;
    start_close_worker(&rig, "thread-close-b").await;
    let handle = rig.workers.clone();
    rig.system.shutdown().await;
    assert_eq!(
        log_lines(&replied).len(),
        EXPECTED_CLOSE_COUNT,
        "both closes must reply together before timeout"
    );
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.workers.len(), EXPECTED_CLOSE_COUNT);
    assert!(
        snapshot
            .workers
            .iter()
            .all(|worker| worker.status == WorkerStatus::Stopped)
    );
    let close_count = log_lines(&request_log)
        .iter()
        .filter(|line| line.as_str() == "session/close")
        .count();
    assert_eq!(close_count, EXPECTED_CLOSE_COUNT);
}
