mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING,
    DeliveryChoice, RELEASE_WORKER_ACTION_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_INTERRUPTED,
};
use raktar_messages::{ActivityItemRecord, Value, record_field};
use raktar_server::command_task::CommandOutcome;
use raktar_server::provider_worker::WorkerStatus;
use raktar_server::thread_parts::ThreadProjection;
use raktar_store::ActionStatus;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const AGENT_COMMAND_ID: &str = "cmd-agent";
const RETIRE_COMMAND_ID: &str = "cmd-retire";
const STOP_PLAN_COMMAND_ID: &str = "cmd-stop-plan";
const PLAN_ITEM_TYPE: &str = "plan";
const FIELD_STEPS: &str = "steps";
const FIELD_TEXT: &str = "text";
const FIELD_STATE: &str = "state";
const PID_FILE_NAME: &str = "agent.pid";
const REQUEST_LOG_NAME: &str = "requests.txt";
const GATE_DIR_NAME: &str = "plan-gate";
const STAGE_1_DONE: &str = "stage-1.done";
const STAGE_2_GO: &str = "stage-2.go";
const STAGE_2_DONE: &str = "stage-2.done";
const STAGE_3_GO: &str = "stage-3.go";
const STAGE_3_DONE: &str = "stage-3.done";
const STAGE_4_GO: &str = "stage-4.go";
const GATE_GO_CONTENT: &[u8] = b"go";
const SESSION_CLOSE_LINE: &str = "session/close";
const SESSION_LOAD_LINE: &str = "session/load";
const STEP_FIRST_OPEN: &str = "First open step";
const STEP_SECOND_OPEN: &str = "Second open step";
const STEP_THIRD_OPEN: &str = "Third open step";
const STEP_KEEP_ONE: &str = "Keep step one";
const STEP_KEEP_TWO: &str = "Keep step two";
const STEP_FOUR_ONE: &str = "Step one done";
const STEP_FOUR_TWO: &str = "Step two running";
const STEP_FOUR_THREE: &str = "Step three pending";
const STEP_FOUR_FOUR: &str = "Step four pending";
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(20);
const WAIT_LIMIT: Duration = common::WAIT_TIMEOUT;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 04 B31 and B33. Retire releases the worker and a later send reopens the thread.
async fn spec04_b31_b33_retire_at_turn_end_releases_worker_and_reactivation_reopens() {
    let rig = start_rig("worker-end-retire", fast_config()).await;
    let pid_file = rig.home.path.join(PID_FILE_NAME);
    let pid_text = path_string(&pid_file);
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "end-turn",
                "--close-session",
                "--load-session",
                "--pid-file",
                &pid_text,
                "--request-log",
                &log_path,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let agent_pid = run_first_turn_and_check_ready(&rig, &pid_file).await;
    retire_and_assert_released(&rig, agent_pid, &log_path).await;
    reactivate_and_assert_reopened(&rig, &log_path).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and A84. Plan status tracks open steps across turn end and stop.
async fn spec05_b25_a84_plan_status_transitions_with_cancelled_reopen_end_and_stop() {
    let rig = start_rig("worker-end-plan-a84", fast_config()).await;
    let gate_dir = rig.home.path.join(GATE_DIR_NAME);
    fs::create_dir_all(&gate_dir).expect("create gate dir");
    let gate_text = path_string(&gate_dir);
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(
            &fake_agent_path(),
            &args(&["--turn-script", "plan-a84", "--plan-gate-dir", &gate_text]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    verify_plan_a84_turn_end(&rig, &gate_dir).await;
    clean_dir(&gate_dir);
    verify_plan_a84_stop(&rig, &gate_dir).await;
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and A84. An empty plan update keeps status running with no steps.
async fn spec05_b25_a84_empty_plan_update_has_status_running() {
    let rig = start_rig("worker-end-plan-empty", fast_config()).await;
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(&fake_agent_path(), &args(&["--turn-script", "plan-empty"])),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-empty",
        THREAD_ID,
        "message-empty",
        "Send empty plan",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_RUNNING);
    assert!(plan_steps(item).is_empty());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25. A removed plan keeps its row as completed with the last steps.
async fn spec05_b25_taken_away_plan_keeps_row_completed_and_last_steps() {
    let rig = start_rig("worker-end-plan-removed", fast_config()).await;
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(
            &fake_agent_path(),
            &args(&["--turn-script", "plan-removed"]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-removed",
        THREAD_ID,
        "message-removed",
        "Send removed plan",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(
        plan_steps(item),
        vec![
            (STEP_KEEP_ONE, ACTIVITY_ITEM_STATUS_RUNNING),
            (STEP_KEEP_TWO, ACTIVITY_ITEM_STATUS_PENDING),
        ]
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and 11 B63. A removed four-step plan keeps all four steps and status completed.
async fn spec05_b25_b63_removed_four_step_plan_keeps_all_four_steps_and_completes() {
    let rig = start_rig("worker-end-plan-four-removed", fast_config()).await;
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(
            &fake_agent_path(),
            &args(&["--turn-script", "plan-four-removed"]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-four-removed",
        THREAD_ID,
        "message-four-removed",
        "Send removed four-step plan",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(
        plan_steps(item),
        vec![
            (STEP_FOUR_ONE, ACTIVITY_ITEM_STATUS_COMPLETED),
            (STEP_FOUR_TWO, ACTIVITY_ITEM_STATUS_RUNNING),
            (STEP_FOUR_THREE, ACTIVITY_ITEM_STATUS_PENDING),
            (STEP_FOUR_FOUR, ACTIVITY_ITEM_STATUS_PENDING),
        ]
    );
    stop_rig(rig).await;
}

async fn run_single_plan_script(
    rig_name: &str,
    script: &str,
    command_id: &str,
    message_id: &str,
    expected_status: &str,
) {
    let rig = start_rig(rig_name, fast_config()).await;
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(&fake_agent_path(), &args(&["--turn-script", script])),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        command_id,
        THREAD_ID,
        message_id,
        "Run scripted plan turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, expected_status);
    assert!(plan_steps(item).is_empty());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and 11 B63. An empty step list after four steps clears steps and stays running.
async fn spec05_b25_b63_empty_update_after_four_steps_clears_steps_and_runs() {
    run_single_plan_script(
        "worker-end-plan-four-empty",
        "plan-four-then-empty",
        "cmd-send-four-empty",
        "message-four-empty",
        ACTIVITY_ITEM_STATUS_RUNNING,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and 11 B63. Cancelling every step after four steps clears steps and completes.
async fn spec05_b25_b63_all_cancelled_after_four_steps_clears_steps_and_completes() {
    run_single_plan_script(
        "worker-end-plan-four-cancelled",
        "plan-four-then-cancelled",
        "cmd-send-four-cancelled",
        "message-four-cancelled",
        ACTIVITY_ITEM_STATUS_COMPLETED,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25 and 11 B63. A first all-cancelled plan update has no steps and status completed.
async fn spec05_b25_b63_first_all_cancelled_plan_has_empty_steps_and_completes() {
    run_single_plan_script(
        "worker-end-plan-first-cancelled",
        "plan-first-cancelled",
        "cmd-send-first-cancelled",
        "message-first-cancelled",
        ACTIVITY_ITEM_STATUS_COMPLETED,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B25. A completed plan that receives an empty step list moves back to running with no steps.
async fn spec05_b25_completed_plan_reopens_to_running_with_no_steps_on_empty_update() {
    let rig = start_rig("worker-end-plan-completed-empty", fast_config()).await;
    let gate_dir = rig.home.path.join(GATE_DIR_NAME);
    fs::create_dir_all(&gate_dir).expect("create gate dir");
    let gate_text = path_string(&gate_dir);
    save_agent(
        &rig,
        AGENT_COMMAND_ID,
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "plan-completed-then-empty",
                "--plan-gate-dir",
                &gate_text,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-completed-empty",
        THREAD_ID,
        "message-completed-empty",
        "Complete plan then clear",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_file_exists(&gate_dir.join(STAGE_1_DONE)).await;
    let completed = wait_plan_status(&rig, &run_id, ACTIVITY_ITEM_STATUS_COMPLETED).await;
    assert_eq!(plan_steps(find_plan_item(&completed, &run_id)).len(), 4);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_file_exists(&gate_dir.join(STAGE_2_DONE)).await;
    write_gate(&gate_dir, STAGE_3_GO);
    let final_state =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&final_state, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_RUNNING);
    assert!(plan_steps(item).is_empty());
    stop_rig(rig).await;
}

async fn run_first_turn_and_check_ready(rig: &WorkerRig, pid_file: &Path) -> u32 {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "First message",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let pid = wait_pid_file(pid_file).await;
    assert!(process_alive(pid), "agent process must be alive");
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    pid
}

async fn retire_and_assert_released(rig: &WorkerRig, agent_pid: u32, log_path: &str) {
    let handle = rig.system.handle();
    let reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.retire_thread(RETIRE_COMMAND_ID, THREAD_ID),
    )
    .await
    .expect("retire timeout")
    .expect("retire result");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    let projection = turn_support::wait_projection(rig, THREAD_ID, |projection| {
        projection.thread.retired && projection.thread.retired_at.is_some()
    })
    .await;
    assert!(projection.thread.retired);
    assert!(projection.thread.retired_at.is_some());
    turn_support::wait_action(&rig.home, |action| {
        action.kind == RELEASE_WORKER_ACTION_KIND && action.status == ActionStatus::Succeeded
    })
    .await;
    wait_process_ended(agent_pid).await;
    assert!(turn_support::has_log_line(log_path, SESSION_CLOSE_LINE));
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Stopped);
    let conversation = snapshot
        .conversations
        .iter()
        .find(|record| record.thread_id == THREAD_ID)
        .expect("conversation record");
    assert_eq!(conversation.worker_id, None);
}

async fn reactivate_and_assert_reopened(rig: &WorkerRig, log_path: &str) {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-2",
        THREAD_ID,
        "message-2",
        "Second message",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert!(!projection.thread.retired);
    assert!(projection.thread.retired_at.is_none());
    assert!(turn_support::has_log_line(log_path, SESSION_LOAD_LINE));
}

async fn verify_plan_a84_turn_end(rig: &WorkerRig, gate_dir: &Path) {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-plan-1",
        THREAD_ID,
        "message-plan-1",
        "Plan run one",
        DeliveryChoice::Automatic,
    )
    .await;
    advance_plan_a84_stages(rig, gate_dir, &run_id).await;
    write_gate(gate_dir, STAGE_4_GO);
    let projection =
        turn_support::wait_run_status(rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_RUNNING);
}

async fn verify_plan_a84_stop(rig: &WorkerRig, gate_dir: &Path) {
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-plan-2",
        THREAD_ID,
        "message-plan-2",
        "Plan run two",
        DeliveryChoice::Automatic,
    )
    .await;
    advance_plan_a84_stages(rig, gate_dir, &run_id).await;
    turn_support::stop_thread(&handle, STOP_PLAN_COMMAND_ID, THREAD_ID).await;
    let projection =
        turn_support::wait_run_status(rig, THREAD_ID, &run_id, THREAD_STATUS_INTERRUPTED).await;
    let item = find_plan_item(&projection, &run_id);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_RUNNING);
}

async fn advance_plan_a84_stages(rig: &WorkerRig, gate_dir: &Path, run_id: &str) {
    wait_file_exists(&gate_dir.join(STAGE_1_DONE)).await;
    let stage_1 = wait_plan_status(rig, run_id, ACTIVITY_ITEM_STATUS_RUNNING).await;
    assert_eq!(
        plan_steps(find_plan_item(&stage_1, run_id)),
        vec![
            (STEP_FIRST_OPEN, ACTIVITY_ITEM_STATUS_PENDING),
            (STEP_SECOND_OPEN, ACTIVITY_ITEM_STATUS_RUNNING),
        ]
    );
    write_gate(gate_dir, STAGE_2_GO);
    wait_file_exists(&gate_dir.join(STAGE_2_DONE)).await;
    let stage_2 = wait_plan_status(rig, run_id, ACTIVITY_ITEM_STATUS_COMPLETED).await;
    assert_eq!(
        plan_steps(find_plan_item(&stage_2, run_id)),
        vec![(STEP_FIRST_OPEN, ACTIVITY_ITEM_STATUS_COMPLETED)]
    );
    write_gate(gate_dir, STAGE_3_GO);
    wait_file_exists(&gate_dir.join(STAGE_3_DONE)).await;
    let stage_3 = wait_plan_status(rig, run_id, ACTIVITY_ITEM_STATUS_RUNNING).await;
    assert_eq!(
        plan_steps(find_plan_item(&stage_3, run_id)),
        vec![
            (STEP_FIRST_OPEN, ACTIVITY_ITEM_STATUS_COMPLETED),
            (STEP_THIRD_OPEN, ACTIVITY_ITEM_STATUS_PENDING),
        ]
    );
}

async fn wait_plan_status(
    rig: &WorkerRig,
    run_id: &str,
    expected_status: &str,
) -> ThreadProjection {
    turn_support::wait_projection(rig, THREAD_ID, |projection| {
        projection.items.iter().any(|item| {
            item.item_type == PLAN_ITEM_TYPE
                && item.run_id.as_deref() == Some(run_id)
                && item.status == expected_status
        })
    })
    .await
}

fn find_plan_item<'a>(projection: &'a ThreadProjection, run_id: &str) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| item.item_type == PLAN_ITEM_TYPE && item.run_id.as_deref() == Some(run_id))
        .expect("plan item")
}

fn plan_steps(item: &ActivityItemRecord) -> Vec<(&str, &str)> {
    let Value::List(entries) = record_field(&item.body, FIELD_STEPS).expect("steps field") else {
        panic!("steps field must be a list");
    };
    entries
        .iter()
        .map(|entry| {
            let text = match record_field(entry, FIELD_TEXT).expect("step text") {
                Value::Text(value) => value.as_str(),
                other => panic!("step text must be text, got {other:?}"),
            };
            let state = match record_field(entry, FIELD_STATE).expect("step state") {
                Value::Text(value) => value.as_str(),
                other => panic!("step state must be text, got {other:?}"),
            };
            (text, state)
        })
        .collect()
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn write_gate(gate_dir: &Path, name: &str) {
    fs::write(gate_dir.join(name), GATE_GO_CONTENT).expect("write gate file");
}

fn clean_dir(dir: &Path) {
    for entry in fs::read_dir(dir).expect("read gate dir") {
        let path = entry.expect("gate dir entry").path();
        fs::remove_file(path).expect("remove gate file");
    }
}

async fn wait_file_exists(path: &Path) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if path.is_file() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for file");
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_pid_file(path: &Path) -> u32 {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the agent pid file"
        );
        tokio::time::sleep(PROCESS_POLL_INTERVAL).await;
    }
}

async fn wait_process_ended(pid: u32) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if !process_alive(pid) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the agent process stayed alive after release"
        );
        tokio::time::sleep(PROCESS_POLL_INTERVAL).await;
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
