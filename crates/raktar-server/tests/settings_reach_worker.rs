mod common;
mod conversation_support;
mod engine_support;
mod settings_reach_worker_support;

use std::path::{Path, PathBuf};

use common::process::{process_alive, wait_process_gone};
use common::{TempHome, WAIT_TIMEOUT};
use conversation_support::{
    RunningServer, count_log_line, log_lines, thread_projection, wait_run_running,
};
use engine_support::{fake_agent_path, workspace_folder};
use serde_json::Value;
use settings_reach_worker_support::{
    AgentSettingsSpec, COUNT_FOUR, COUNT_ONE, COUNT_THREE, COUNT_TWO, COUNT_ZERO, DEFAULT_MODEL,
    DELIVERY_AUTOMATIC, ITEM_APPROVAL_REQUEST, ITEM_COMMAND, ITEM_ERROR, ITEM_FILE_READ,
    ITEM_MESSAGE, ITEM_PLAN, MESSAGE_TEXT_MARKER, MODE_ASK_FIRST, OPEN_TOOL_OUTPUT_MARKER,
    PENDING_PLAN_MARKER, PENDING_TOOL_TITLE_MARKER, PROVIDER_DISABLED, PROVIDER_READY,
    REQ_SESSION_LOAD, REQ_SESSION_PROMPT, RUN_COMPLETED, RUN_FAILED, STATUS_CANCELLED,
    STATUS_INTERRUPTED, STATUS_PENDING, STATUS_RUNNING, STATUS_WAITING, THREAD_ONE,
    THREAD_ONE_TITLE, THREAD_TWO, THREAD_TWO_TITLE, active_run_id, add_open_thread, add_thread,
    args_vec, assert_failed_with_error, copy_fake_agent, end_turn_args, env_var, find_item,
    find_item_id, find_item_id_by_type_and_status, has_any_item_of_type, item_status, path_text,
    pending_request_count, remove_gate, run_by_id, save_enabled_args, save_settings_wait_status,
    send_text, wait_completed_count, wait_pid_log_len, wait_projection, wait_run_id_with_status,
    wait_run_status_for_id, write_gate,
};

const RENAMED_DISPLAY_NAME: &str = "Renamed Local Agent";
const TEST_VAR_NAME: &str = "TEST_VAR";
const SECRET_VAR_NAME: &str = "SECRET_VAR";
const TEST_VAR_V1: &str = "v1";
const TEST_VAR_V2: &str = "v2";
const SECRET_VAR_S1: &str = "s1";
const SECRET_VAR_S2: &str = "s2";
const EXPECTED_ENV_V1: &str = "TEST_VAR=v1";
const EXPECTED_ENV_V2: &str = "TEST_VAR=v2";
const PLAN_STEP_COUNT: usize = 3;

struct TwoThreadPaths {
    gate: PathBuf,
    pid_one: PathBuf,
    req_one: PathBuf,
    pid_two: PathBuf,
    req_two: PathBuf,
}

impl TwoThreadPaths {
    fn new(home: &TempHome) -> Self {
        Self {
            gate: home.path.join("prompt-gate"),
            pid_one: home.path.join("pid-log-1"),
            req_one: home.path.join("req-log-1"),
            pid_two: home.path.join("pid-log-2"),
            req_two: home.path.join("req-log-2"),
        }
    }
}

struct OpenItemsSnapshot {
    run_id: String,
    cmd_id: String,
    read_id: String,
    msg_id: String,
    plan_1_id: String,
    plan_1_steps: Value,
    plan_2_id: String,
    plan_2_steps: Value,
}

fn env_pair(test_val: &str, secret_val: &str, redacted: bool) -> Vec<Value> {
    vec![
        env_var(TEST_VAR_NAME, test_val, false, false),
        env_var(SECRET_VAR_NAME, secret_val, true, redacted),
    ]
}

fn start_two_threads_and_get_pids(server: &RunningServer, pid_log: &Path) -> (u32, u32) {
    add_open_thread(server, THREAD_ONE, THREAD_ONE_TITLE);
    add_open_thread(server, THREAD_TWO, THREAD_TWO_TITLE);
    send_text(server, THREAD_ONE, "m-t1-1", "first", DELIVERY_AUTOMATIC);
    let pid_1 = wait_pid_log_len(pid_log, COUNT_ONE)[COUNT_ZERO];
    wait_run_id_with_status(server, THREAD_ONE, RUN_COMPLETED);
    send_text(server, THREAD_TWO, "m-t2-1", "second", DELIVERY_AUTOMATIC);
    let pid_2 = wait_pid_log_len(pid_log, COUNT_TWO)[COUNT_ONE];
    wait_run_id_with_status(server, THREAD_TWO, RUN_COMPLETED);
    assert_ne!(pid_1, pid_2);
    assert!(process_alive(pid_1));
    assert!(process_alive(pid_2));
    (pid_1, pid_2)
}

fn check_live_reuse_on_rename_and_same_args(
    server: &RunningServer,
    fake: &Path,
    args: &[String],
    pid_log: &Path,
    pid_1: u32,
    pid_2: u32,
) {
    let renamed = AgentSettingsSpec::enabled(fake, args).with_display_name(RENAMED_DISPLAY_NAME);
    save_settings_wait_status(server, "cmd-rename", &renamed, PROVIDER_READY);
    assert!(process_alive(pid_1));
    assert!(process_alive(pid_2));
    send_text(
        server,
        THREAD_ONE,
        "m-t1-2",
        "reuse worker",
        DELIVERY_AUTOMATIC,
    );
    assert_eq!(wait_pid_log_len(pid_log, COUNT_THREE)[COUNT_TWO], pid_1);
    wait_completed_count(server, THREAD_ONE, COUNT_TWO);
    let same = AgentSettingsSpec::enabled(fake, args).with_display_name(RENAMED_DISPLAY_NAME);
    save_settings_wait_status(server, "cmd-same", &same, PROVIDER_READY);
    assert!(process_alive(pid_1));
    assert!(process_alive(pid_2));
}

fn check_active_and_idle_after_arg_change(
    server: &RunningServer,
    paths: &TwoThreadPaths,
    fake: &Path,
    pid_1: u32,
    pid_2: u32,
) {
    remove_gate(&paths.gate);
    send_text(
        server,
        THREAD_ONE,
        "m-t1-3",
        "stay running",
        DELIVERY_AUTOMATIC,
    );
    let run_id = active_run_id(&wait_run_running(server.port, &server.session, THREAD_ONE));
    let new_args = end_turn_args(&paths.pid_two, &paths.req_two);
    save_enabled_args(server, "cmd-change-args", fake, &new_args);
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    assert!(wait_process_gone(pid_2, WAIT_TIMEOUT));
    let t1_after = wait_run_status_for_id(server, THREAD_ONE, &run_id, RUN_FAILED);
    assert_failed_with_error(&t1_after, &run_id);
    let t2_after = thread_projection(server.port, &server.session, THREAD_TWO);
    assert!(!has_any_item_of_type(&t2_after, ITEM_ERROR));
    assert_eq!(t2_after["thread"]["status"], RUN_COMPLETED);
}

fn check_reactivate_and_disable(
    server: &RunningServer,
    paths: &TwoThreadPaths,
    fake: &Path,
    pid_1: u32,
    pid_2: u32,
) {
    send_text(
        server,
        THREAD_ONE,
        "m-t1-4",
        "reload one",
        DELIVERY_AUTOMATIC,
    );
    wait_completed_count(server, THREAD_ONE, COUNT_THREE);
    send_text(
        server,
        THREAD_TWO,
        "m-t2-2",
        "reload two",
        DELIVERY_AUTOMATIC,
    );
    wait_completed_count(server, THREAD_TWO, COUNT_TWO);
    let pids_2 = wait_pid_log_len(&paths.pid_two, COUNT_TWO);
    let (pid_3, pid_4) = (pids_2[COUNT_ZERO], pids_2[COUNT_ONE]);
    assert_ne!(pid_3, pid_4);
    assert!(pid_3 != pid_1 && pid_3 != pid_2);
    assert!(pid_4 != pid_1 && pid_4 != pid_2);
    assert!(process_alive(pid_3));
    assert!(process_alive(pid_4));
    assert!(count_log_line(&paths.req_two, REQ_SESSION_LOAD) >= COUNT_TWO);
    assert_eq!(
        count_log_line(&paths.req_two, REQ_SESSION_PROMPT),
        COUNT_TWO
    );
    let args_2 = end_turn_args(&paths.pid_two, &paths.req_two);
    let disabled = AgentSettingsSpec::enabled(fake, &args_2).with_enabled(false);
    save_settings_wait_status(server, "cmd-disable", &disabled, PROVIDER_DISABLED);
    assert!(wait_process_gone(pid_3, WAIT_TIMEOUT));
    assert!(wait_process_gone(pid_4, WAIT_TIMEOUT));
}

#[test]
fn spec05_a81_b206_b207_two_threads_display_name_same_args_active_idle_and_disable() {
    let home = TempHome::new("settings-two-threads");
    let workspace = workspace_folder(&home);
    let paths = TwoThreadPaths::new(&home);
    write_gate(&paths.gate);
    let fake = fake_agent_path();
    let server = RunningServer::start(&home);
    let args_1 = args_vec(&[
        "--load-session",
        "--turn-script",
        "end-turn",
        "--prompt-wait-for",
        &path_text(&paths.gate),
        "--prompt-pid-log",
        &path_text(&paths.pid_one),
        "--request-log",
        &path_text(&paths.req_one),
    ]);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    let (pid_1, pid_2) = start_two_threads_and_get_pids(&server, &paths.pid_one);
    check_live_reuse_on_rename_and_same_args(&server, &fake, &args_1, &paths.pid_one, pid_1, pid_2);
    check_active_and_idle_after_arg_change(&server, &paths, &fake, pid_1, pid_2);
    check_reactivate_and_disable(&server, &paths, &fake, pid_1, pid_2);
    server.stop_in_order();
}

fn steps_have_marker(steps: &[Value], marker: &str) -> bool {
    steps
        .iter()
        .any(|s| s["text"].as_str().is_some_and(|t| t.contains(marker)))
}

fn find_plan<F: Fn(&[Value]) -> bool>(proj: &Value, pred: F) -> Option<(String, Value)> {
    proj["items"].as_array()?.iter().find_map(|item| {
        let steps = item["body"]["steps"].as_array()?;
        if item["type"] == ITEM_PLAN && item["status"] == STATUS_RUNNING && pred(steps) {
            Some((
                item["item_id"].as_str()?.to_string(),
                item["body"]["steps"].clone(),
            ))
        } else {
            None
        }
    })
}

fn try_capture_open_items(proj: &Value) -> Option<OpenItemsSnapshot> {
    let cmd_id = find_item_id(
        proj,
        ITEM_COMMAND,
        STATUS_RUNNING,
        "output",
        OPEN_TOOL_OUTPUT_MARKER,
    )?;
    let read_id = find_item_id(
        proj,
        ITEM_FILE_READ,
        STATUS_PENDING,
        "title",
        PENDING_TOOL_TITLE_MARKER,
    )?;
    let msg_id = find_item_id(
        proj,
        ITEM_MESSAGE,
        STATUS_RUNNING,
        "text",
        MESSAGE_TEXT_MARKER,
    )?;
    let (plan_1_id, plan_1_steps) = find_plan(proj, |steps| {
        steps.len() == PLAN_STEP_COUNT && !steps_have_marker(steps, PENDING_PLAN_MARKER)
    })?;
    let (plan_2_id, plan_2_steps) =
        find_plan(proj, |steps| steps_have_marker(steps, PENDING_PLAN_MARKER))?;
    let run_id = proj["runs"][COUNT_ZERO]["run_id"].as_str()?.to_string();
    Some(OpenItemsSnapshot {
        run_id,
        cmd_id,
        read_id,
        msg_id,
        plan_1_id,
        plan_1_steps,
        plan_2_id,
        plan_2_steps,
    })
}

fn assert_thread_one_after_close(proj: &Value, open: &OpenItemsSnapshot) {
    assert_eq!(
        run_by_id(proj, &open.run_id).and_then(|r| r["status"].as_str()),
        Some(RUN_FAILED)
    );
    assert_failed_with_error(proj, &open.run_id);
    assert_eq!(
        item_status(proj, &open.cmd_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
    assert_eq!(
        item_status(proj, &open.read_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
    let msg = find_item(proj, &open.msg_id).expect("message item");
    assert_eq!(msg["status"], STATUS_INTERRUPTED);
    assert!(
        msg["body"]["text"]
            .as_str()
            .is_some_and(|t| t.contains(MESSAGE_TEXT_MARKER))
    );
    assert_ne!(msg.get("streaming"), Some(&Value::Bool(true)));
    // Spec 05 B25: closing a worker keeps plan items running with their steps.
    let plan_1 = find_item(proj, &open.plan_1_id).expect("plan 1 item");
    assert_eq!(plan_1["status"], STATUS_RUNNING);
    assert_eq!(plan_1["body"]["steps"], open.plan_1_steps);
    let plan_2 = find_item(proj, &open.plan_2_id).expect("plan 2 item");
    assert_eq!(plan_2["status"], STATUS_RUNNING);
    assert_eq!(plan_2["body"]["steps"], open.plan_2_steps);
}

fn check_open_items_thread_one(
    server: &RunningServer,
    fake: &Path,
    pid_1_log: &Path,
    pid_2_log: &Path,
    req_2_log: &Path,
) -> OpenItemsSnapshot {
    add_open_thread(server, THREAD_ONE, THREAD_ONE_TITLE);
    send_text(
        server,
        THREAD_ONE,
        "m-t1-1",
        "open items",
        DELIVERY_AUTOMATIC,
    );
    let pid_1 = wait_pid_log_len(pid_1_log, COUNT_ONE)[COUNT_ZERO];
    let open = try_capture_open_items(&wait_projection(
        server,
        THREAD_ONE,
        "all 5 open items",
        |p| try_capture_open_items(p).is_some(),
    ))
    .expect("captured open items");
    let args_2 = args_vec(&[
        "--load-session",
        "--turn-script",
        "full",
        "--prompt-pid-log",
        &path_text(pid_2_log),
        "--request-log",
        &path_text(req_2_log),
    ]);
    save_enabled_args(server, "cmd-agent-2", fake, &args_2);
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    let after = wait_run_status_for_id(server, THREAD_ONE, &open.run_id, RUN_FAILED);
    assert_thread_one_after_close(&after, &open);
    open
}

fn wait_pending_approval_items(server: &RunningServer) -> (String, String, String) {
    let waiting = wait_projection(server, THREAD_TWO, "pending approval request", |proj| {
        pending_request_count(proj) == COUNT_ONE
            && proj["items"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .any(|i| i["type"] == ITEM_COMMAND && i["status"] == STATUS_RUNNING)
                    && items.iter().any(|i| {
                        i["type"] == ITEM_APPROVAL_REQUEST && i["status"] == STATUS_WAITING
                    })
            })
    });
    let cmd_id = find_item_id_by_type_and_status(&waiting, ITEM_COMMAND, STATUS_RUNNING);
    let req_id = find_item_id_by_type_and_status(&waiting, ITEM_APPROVAL_REQUEST, STATUS_WAITING);
    let run_id = waiting["runs"][COUNT_ZERO]["run_id"]
        .as_str()
        .expect("run id")
        .to_string();
    (run_id, cmd_id, req_id)
}

fn assert_thread_two_after_close(proj: &Value, run_id: &str, cmd_id: &str, req_id: &str) {
    assert_eq!(
        run_by_id(proj, run_id).and_then(|r| r["status"].as_str()),
        Some(RUN_FAILED)
    );
    assert_failed_with_error(proj, run_id);
    assert_eq!(pending_request_count(proj), COUNT_ZERO);
    assert_eq!(item_status(proj, req_id).as_deref(), Some(STATUS_CANCELLED));
    assert_eq!(
        item_status(proj, cmd_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
}

fn check_pending_request_thread_two(
    server: &RunningServer,
    fake: &Path,
    pid_3_log: &Path,
    req_3_log: &Path,
) -> (String, String, String) {
    add_thread(
        server,
        THREAD_TWO,
        THREAD_TWO_TITLE,
        DEFAULT_MODEL,
        MODE_ASK_FIRST,
    );
    send_text(
        server,
        THREAD_TWO,
        "m-t2-1",
        "ask approval",
        DELIVERY_AUTOMATIC,
    );
    let (run_id, cmd_id, req_id) = wait_pending_approval_items(server);
    let args_3 = end_turn_args(pid_3_log, req_3_log);
    save_enabled_args(server, "cmd-agent-3", fake, &args_3);
    let after = wait_run_status_for_id(server, THREAD_TWO, &run_id, RUN_FAILED);
    assert_thread_two_after_close(&after, &run_id, &cmd_id, &req_id);
    (run_id, cmd_id, req_id)
}

#[test]
fn spec05_a81_b207_open_tool_calls_interrupted_and_pending_request_cancelled() {
    let home = TempHome::new("settings-open-items");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let (pid_1_log, pid_2_log) = (home.path.join("pid-log-1"), home.path.join("pid-log-2"));
    let (req_2_log, pid_3_log) = (home.path.join("req-log-2"), home.path.join("pid-log-3"));
    let req_3_log = home.path.join("req-log-3");
    let server = RunningServer::start(&home);
    let args_1 = args_vec(&[
        "--load-session",
        "--turn-script",
        "open-items",
        "--prompt-pid-log",
        &path_text(&pid_1_log),
    ]);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    let open = check_open_items_thread_one(&server, &fake, &pid_1_log, &pid_2_log, &req_2_log);
    let (run_2, cmd_2, req_2) =
        check_pending_request_thread_two(&server, &fake, &pid_3_log, &req_3_log);
    server.stop_in_order();
    let restarted = RunningServer::start(&home);
    let t1_after = thread_projection(restarted.port, &restarted.session, THREAD_ONE);
    assert_thread_one_after_close(&t1_after, &open);
    let t2_after = thread_projection(restarted.port, &restarted.session, THREAD_TWO);
    assert_thread_two_after_close(&t2_after, &run_2, &cmd_2, &req_2);
    restarted.stop_in_order();
}

fn save_env_step(
    server: &RunningServer,
    cmd_id: &str,
    exe: &Path,
    args: &[String],
    env: Vec<Value>,
) {
    let spec = AgentSettingsSpec::enabled(exe, args).with_env(env);
    save_settings_wait_status(server, cmd_id, &spec, PROVIDER_READY);
}

fn run_env_turn(server: &RunningServer, msg_id: &str, expected_completed: usize) {
    send_text(server, THREAD_ONE, msg_id, "check env", DELIVERY_AUTOMATIC);
    wait_completed_count(server, THREAD_ONE, expected_completed);
}

fn next_env_pid(
    server: &RunningServer,
    prev_pid: u32,
    msg_id: &str,
    pid_log: &Path,
    count: usize,
) -> u32 {
    assert!(wait_process_gone(prev_pid, WAIT_TIMEOUT));
    run_env_turn(server, msg_id, count);
    let pid = wait_pid_log_len(pid_log, count)[count - COUNT_ONE];
    assert_ne!(pid, prev_pid);
    pid
}

fn check_plain_env_change(
    server: &RunningServer,
    fake: &Path,
    args: &[String],
    pid_log: &Path,
    env_log: &Path,
    pid_1: u32,
) -> u32 {
    let same = env_pair(TEST_VAR_V1, "", true);
    save_env_step(server, "cmd-agent-redacted", fake, args, same);
    assert!(process_alive(pid_1));
    let v2 = env_pair(TEST_VAR_V2, "", true);
    save_env_step(server, "cmd-agent-v2", fake, args, v2);
    let pid_2 = next_env_pid(server, pid_1, "m-2", pid_log, COUNT_TWO);
    assert!(log_lines(env_log).iter().any(|l| l == EXPECTED_ENV_V2));
    pid_2
}

fn check_secret_and_program_changes(
    server: &RunningServer,
    home: &TempHome,
    fake: &Path,
    args: &[String],
    pid_log: &Path,
    pid_2: u32,
) {
    let s2 = env_pair(TEST_VAR_V2, SECRET_VAR_S2, false);
    save_env_step(server, "cmd-agent-s2", fake, args, s2);
    let pid_3 = next_env_pid(server, pid_2, "m-3", pid_log, COUNT_THREE);
    let copy_exe = copy_fake_agent(&home.path);
    let keep = env_pair(TEST_VAR_V2, "", true);
    save_env_step(server, "cmd-agent-exe", &copy_exe, args, keep);
    next_env_pid(server, pid_3, "m-4", pid_log, COUNT_FOUR);
}

#[test]
fn spec05_b206_program_and_variable_changes_close_live_worker() {
    let home = TempHome::new("settings-env-program");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let (pid_log, env_log) = (home.path.join("pid-log-1"), home.path.join("env-log"));
    let server = RunningServer::start(&home);
    let args = args_vec(&[
        "--load-session",
        "--turn-script",
        "end-turn",
        "--prompt-pid-log",
        &path_text(&pid_log),
        "--log-env-name",
        TEST_VAR_NAME,
        "--log-env-file",
        &path_text(&env_log),
    ]);
    let env_1 = env_pair(TEST_VAR_V1, SECRET_VAR_S1, false);
    save_env_step(&server, "cmd-agent-1", &fake, &args, env_1);
    server.create_project(&workspace);
    add_open_thread(&server, THREAD_ONE, THREAD_ONE_TITLE);
    run_env_turn(&server, "m-1", COUNT_ONE);
    let pid_1 = wait_pid_log_len(&pid_log, COUNT_ONE)[COUNT_ZERO];
    assert!(log_lines(&env_log).iter().any(|l| l == EXPECTED_ENV_V1));
    let pid_2 = check_plain_env_change(&server, &fake, &args, &pid_log, &env_log, pid_1);
    check_secret_and_program_changes(&server, &home, &fake, &args, &pid_log, pid_2);
    server.stop_in_order();
}
