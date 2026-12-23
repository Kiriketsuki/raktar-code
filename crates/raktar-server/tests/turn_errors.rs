mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
};

const MESSAGE_FIELD: &str = "message";
const TAG_FIELD: &str = "tag";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_b12_b13_e11_missing_workspace_root_fails_with_folder_name() {
    let rig = start_rig("turn-missing-root", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-root.txt");
    let run_counter = turn_support::log_path(&rig.home, "runs-root.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--request-log",
                &request_log,
                "--run-counter",
                &run_counter,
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
        "First turn",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(&rig, "thread-1", &first_run, THREAD_STATUS_COMPLETED).await;
    let snapshot = rig.workers.snapshot();
    let folder = rig.workspace.to_string_lossy().into_owned();
    assert_eq!(snapshot.workers[0].folder, folder);
    let worker_id = snapshot.workers[0].id.clone();
    assert_eq!(turn_support::counter_lines(&run_counter), 1);
    assert!(rig.workers.close_worker(&worker_id).await);
    fs::remove_dir_all(&rig.workspace).expect("remove workspace");
    let second_run = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        "thread-1",
        "message-2",
        "Second turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &second_run, THREAD_STATUS_FAILED).await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == second_run)
        .expect("second run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.attempt_id == run.current_attempt.as_deref().unwrap_or_default())
        .expect("attempt");
    assert_eq!(attempt.status, THREAD_STATUS_FAILED);
    assert_eq!(projection.thread.status, THREAD_STATUS_FAILED);
    let error = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR
                && item.run_id.as_deref() == Some(second_run.as_str())
        })
        .expect("missing workspace error item");
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some("invalid-folder")
    );
    let message = turn_support::body_text(error, MESSAGE_FIELD).expect("error message");
    assert!(message.contains(&folder));
    assert_eq!(turn_support::counter_lines(&run_counter), 1);
    stop_rig(rig).await;
}
