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
use settings_reach_worker_support::{
    AgentSettingsSpec, DEFAULT_MODEL, DELIVERY_AUTOMATIC, DELIVERY_QUEUE, ITEM_APPROVAL_REQUEST,
    ITEM_COMMAND, ITEM_ERROR, ITEM_FILE_READ, MODE_ASK_FIRST, MODE_UNRESTRICTED,
    OPEN_TOOL_OUTPUT_MARKER, PENDING_TOOL_TITLE_MARKER, PROVIDER_DISABLED, PROVIDER_READY,
    RUN_COMPLETED, RUN_FAILED, RUN_QUEUED, RUN_RUNNING, STATUS_CANCELLED, STATUS_INTERRUPTED,
    STATUS_PENDING, STATUS_RUNNING, STATUS_WAITING, THREAD_ONE, THREAD_ONE_TITLE, THREAD_TWO,
    THREAD_TWO_TITLE, active_run_id, args_vec, assert_failed_with_error, copy_fake_agent,
    create_thread, end_turn_args, env_var, find_item_id, find_item_id_by_type_and_status,
    has_any_item_of_type, item_status, path_text, pending_request_count, read_pid_log, remove_gate,
    run_by_id, save_enabled_args, save_settings_wait_status, send_message, wait_completed_count,
    wait_path_exists, wait_pid_log_len, wait_projection, wait_run_id_with_status,
    wait_run_status_for_id, write_gate,
};

const RENAMED_DISPLAY_NAME: &str = "Renamed Local Agent";
const TEST_VAR_NAME: &str = "TEST_VAR";
const SECRET_VAR_NAME: &str = "SECRET_VAR";
const TEST_VAR_V1: &str = "v1";
const TEST_VAR_V2: &str = "v2";
const SECRET_VAR_S1: &str = "s1";
const SECRET_VAR_S2: &str = "s2";
const MODEL_PAIR_ARG: &str = "a=Alpha,b=Beta";
const MODEL_B: &str = "b";
const EXPECTED_ENV_V1: &str = "TEST_VAR=v1";
const EXPECTED_ENV_V2: &str = "TEST_VAR=v2";
const REQ_SET_CONFIG: &str = "session/set_config_option";
const REQ_SESSION_LOAD: &str = "session/load";
const REQ_SESSION_PROMPT: &str = "session/prompt";
const COUNT_ZERO: usize = 0;
const COUNT_ONE: usize = 1;
const COUNT_TWO: usize = 2;
const COUNT_THREE: usize = 3;
const COUNT_FOUR: usize = 4;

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

fn start_two_threads_and_get_pids(server: &RunningServer, pid_log: &Path) -> (u32, u32) {
    create_thread(
        server,
        "cmd-t1",
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    create_thread(
        server,
        "cmd-t2",
        THREAD_TWO,
        THREAD_TWO_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    send_message(
        server,
        "cmd-t1-m1",
        THREAD_ONE,
        "m-t1-1",
        "first",
        DELIVERY_AUTOMATIC,
    );
    let pid_1 = wait_pid_log_len(pid_log, COUNT_ONE)[COUNT_ZERO];
    wait_run_id_with_status(server, THREAD_ONE, RUN_COMPLETED);
    send_message(
        server,
        "cmd-t2-m1",
        THREAD_TWO,
        "m-t2-1",
        "second",
        DELIVERY_AUTOMATIC,
    );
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
    send_message(
        server,
        "cmd-t1-m2",
        THREAD_ONE,
        "m-t1-2",
        "reuse worker",
        DELIVERY_AUTOMATIC,
    );
    let reused = wait_pid_log_len(pid_log, COUNT_THREE);
    assert_eq!(reused[COUNT_TWO], pid_1);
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
    send_message(
        server,
        "cmd-t1-m3",
        THREAD_ONE,
        "m-t1-3",
        "stay running",
        DELIVERY_AUTOMATIC,
    );
    let running = wait_run_running(server.port, &server.session, THREAD_ONE);
    let run_id = active_run_id(&running);
    let new_args = end_turn_args(&paths.pid_two, &paths.req_two);
    save_settings_wait_status(
        server,
        "cmd-change-args",
        &AgentSettingsSpec::enabled(fake, &new_args),
        PROVIDER_READY,
    );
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
    send_message(
        server,
        "cmd-t1-m4",
        THREAD_ONE,
        "m-t1-4",
        "reload one",
        DELIVERY_AUTOMATIC,
    );
    send_message(
        server,
        "cmd-t2-m2",
        THREAD_TWO,
        "m-t2-2",
        "reload two",
        DELIVERY_AUTOMATIC,
    );
    let pids_2 = wait_pid_log_len(&paths.pid_two, COUNT_TWO);
    let (pid_3, pid_4) = (pids_2[COUNT_ZERO], pids_2[COUNT_ONE]);
    assert_ne!(pid_3, pid_4);
    assert!(pid_3 != pid_1 && pid_3 != pid_2);
    assert!(pid_4 != pid_1 && pid_4 != pid_2);
    assert!(process_alive(pid_3));
    assert!(process_alive(pid_4));
    wait_completed_count(server, THREAD_ONE, COUNT_THREE);
    wait_completed_count(server, THREAD_TWO, COUNT_TWO);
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
    save_settings_wait_status(
        &server,
        "cmd-agent-1",
        &AgentSettingsSpec::enabled(&fake, &args_1),
        PROVIDER_READY,
    );
    server.create_project(&workspace);
    let (pid_1, pid_2) = start_two_threads_and_get_pids(&server, &paths.pid_one);
    check_live_reuse_on_rename_and_same_args(&server, &fake, &args_1, &paths.pid_one, pid_1, pid_2);
    check_active_and_idle_after_arg_change(&server, &paths, &fake, pid_1, pid_2);
    check_reactivate_and_disable(&server, &paths, &fake, pid_1, pid_2);
    server.stop_in_order();
}

fn wait_open_tool_items(server: &RunningServer) -> (String, String, String) {
    let open = wait_projection(server, THREAD_ONE, "open command and file_read", |proj| {
        find_item_id(
            proj,
            ITEM_COMMAND,
            STATUS_RUNNING,
            "output",
            OPEN_TOOL_OUTPUT_MARKER,
        )
        .is_some()
            && find_item_id(
                proj,
                ITEM_FILE_READ,
                STATUS_PENDING,
                "title",
                PENDING_TOOL_TITLE_MARKER,
            )
            .is_some()
    });
    let cmd_id = find_item_id(
        &open,
        ITEM_COMMAND,
        STATUS_RUNNING,
        "output",
        OPEN_TOOL_OUTPUT_MARKER,
    )
    .expect("command item id");
    let read_id = find_item_id(
        &open,
        ITEM_FILE_READ,
        STATUS_PENDING,
        "title",
        PENDING_TOOL_TITLE_MARKER,
    )
    .expect("file_read item id");
    let run_id = open["runs"][COUNT_ZERO]["run_id"]
        .as_str()
        .expect("run id")
        .to_string();
    (run_id, cmd_id, read_id)
}

fn check_open_items_thread_one(
    server: &RunningServer,
    fake: &Path,
    pid_1_log: &Path,
    pid_2_log: &Path,
    req_2_log: &Path,
) {
    create_thread(
        server,
        "cmd-t1",
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    send_message(
        server,
        "cmd-t1-m1",
        THREAD_ONE,
        "m-t1-1",
        "open items",
        DELIVERY_AUTOMATIC,
    );
    let pid_1 = wait_pid_log_len(pid_1_log, COUNT_ONE)[COUNT_ZERO];
    let (run_id, cmd_id, read_id) = wait_open_tool_items(server);
    let pid_2 = path_text(pid_2_log);
    let req_2 = path_text(req_2_log);
    let args_2 = args_vec(&[
        "--load-session",
        "--turn-script",
        "full",
        "--prompt-pid-log",
        &pid_2,
        "--request-log",
        &req_2,
    ]);
    save_enabled_args(server, "cmd-agent-2", fake, &args_2);
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    let after = wait_run_status_for_id(server, THREAD_ONE, &run_id, RUN_FAILED);
    assert_failed_with_error(&after, &run_id);
    assert_eq!(
        item_status(&after, &cmd_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
    assert_eq!(
        item_status(&after, &read_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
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
    let req_item_id =
        find_item_id_by_type_and_status(&waiting, ITEM_APPROVAL_REQUEST, STATUS_WAITING);
    let run_id = waiting["runs"][COUNT_ZERO]["run_id"]
        .as_str()
        .expect("run id")
        .to_string();
    (run_id, cmd_id, req_item_id)
}

fn check_pending_request_thread_two(
    server: &RunningServer,
    fake: &Path,
    pid_3_log: &Path,
    req_3_log: &Path,
) {
    create_thread(
        server,
        "cmd-t2",
        THREAD_TWO,
        THREAD_TWO_TITLE,
        DEFAULT_MODEL,
        MODE_ASK_FIRST,
    );
    send_message(
        server,
        "cmd-t2-m1",
        THREAD_TWO,
        "m-t2-1",
        "ask approval",
        DELIVERY_AUTOMATIC,
    );
    let (run_id, cmd_id, req_item_id) = wait_pending_approval_items(server);
    let args_3 = end_turn_args(pid_3_log, req_3_log);
    save_settings_wait_status(
        server,
        "cmd-agent-3",
        &AgentSettingsSpec::enabled(fake, &args_3),
        PROVIDER_READY,
    );
    let after = wait_run_status_for_id(server, THREAD_TWO, &run_id, RUN_FAILED);
    assert_failed_with_error(&after, &run_id);
    assert_eq!(pending_request_count(&after), COUNT_ZERO);
    assert_eq!(
        item_status(&after, &req_item_id).as_deref(),
        Some(STATUS_CANCELLED)
    );
    assert_eq!(
        item_status(&after, &cmd_id).as_deref(),
        Some(STATUS_INTERRUPTED)
    );
}

#[test]
fn spec05_a81_b207_open_tool_calls_interrupted_and_pending_request_cancelled() {
    let home = TempHome::new("settings-open-items");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let pid_1_log = home.path.join("pid-log-1");
    let pid_2_log = home.path.join("pid-log-2");
    let req_2_log = home.path.join("req-log-2");
    let pid_3_log = home.path.join("pid-log-3");
    let req_3_log = home.path.join("req-log-3");
    let server = RunningServer::start(&home);
    let args_1 = args_vec(&[
        "--load-session",
        "--turn-script",
        "open-items",
        "--prompt-pid-log",
        &path_text(&pid_1_log),
    ]);
    save_settings_wait_status(
        &server,
        "cmd-agent-1",
        &AgentSettingsSpec::enabled(&fake, &args_1),
        PROVIDER_READY,
    );
    server.create_project(&workspace);
    check_open_items_thread_one(&server, &fake, &pid_1_log, &pid_2_log, &req_2_log);
    check_pending_request_thread_two(&server, &fake, &pid_3_log, &req_3_log);
    server.stop_in_order();
}

fn verify_queued_run_after_settings_change(
    server: &RunningServer,
    run_1_id: &str,
    run_2_id: &str,
    pid_1: u32,
    pid_2_log: &Path,
    req_2_log: &Path,
) {
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    let final_proj = wait_projection(
        server,
        THREAD_ONE,
        "run 1 failed and run 2 completed",
        |proj| {
            run_by_id(proj, run_1_id).is_some_and(|r| r["status"] == RUN_FAILED)
                && run_by_id(proj, run_2_id).is_some_and(|r| r["status"] == RUN_COMPLETED)
        },
    );
    assert_failed_with_error(&final_proj, run_1_id);
    let pid_2 = wait_pid_log_len(pid_2_log, COUNT_ONE)[COUNT_ZERO];
    assert_ne!(pid_2, pid_1);
    assert!(count_log_line(req_2_log, REQ_SESSION_LOAD) >= COUNT_ONE);
    assert!(count_log_line(req_2_log, REQ_SESSION_PROMPT) >= COUNT_ONE);
}

fn wait_cancel_args(pid_log: &Path, req_log: &Path) -> Vec<String> {
    let pid = path_text(pid_log);
    let req = path_text(req_log);
    args_vec(&[
        "--load-session",
        "--turn-script",
        "wait-cancel",
        "--ignore-cancel",
        "--prompt-pid-log",
        &pid,
        "--request-log",
        &req,
    ])
}

fn start_running_and_queued(server: &RunningServer, pid_1_log: &Path) -> (String, String, u32) {
    create_thread(
        server,
        "cmd-t1",
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    send_message(
        server,
        "cmd-m1",
        THREAD_ONE,
        "m-1",
        "first wait cancel",
        DELIVERY_AUTOMATIC,
    );
    let run_1_id = wait_run_id_with_status(server, THREAD_ONE, RUN_RUNNING);
    let pid_1 = wait_pid_log_len(pid_1_log, COUNT_ONE)[COUNT_ZERO];
    send_message(
        server,
        "cmd-m2",
        THREAD_ONE,
        "m-2",
        "second queued",
        DELIVERY_QUEUE,
    );
    let run_2_id = wait_run_id_with_status(server, THREAD_ONE, RUN_QUEUED);
    (run_1_id, run_2_id, pid_1)
}

#[test]
fn spec05_a81_b207_queued_message_runs_with_new_settings_and_loads_session() {
    let home = TempHome::new("settings-queued-run");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let (pid_1_log, req_1_log) = (home.path.join("pid-log-1"), home.path.join("req-log-1"));
    let (pid_2_log, req_2_log) = (home.path.join("pid-log-2"), home.path.join("req-log-2"));
    let server = RunningServer::start(&home);
    save_enabled_args(
        &server,
        "cmd-agent-1",
        &fake,
        &wait_cancel_args(&pid_1_log, &req_1_log),
    );
    server.create_project(&workspace);
    let (run_1_id, run_2_id, pid_1) = start_running_and_queued(&server, &pid_1_log);
    save_enabled_args(
        &server,
        "cmd-agent-2",
        &fake,
        &end_turn_args(&pid_2_log, &req_2_log),
    );
    verify_queued_run_after_settings_change(
        &server, &run_1_id, &run_2_id, pid_1, &pid_2_log, &req_2_log,
    );
    server.stop_in_order();
}

fn verify_turn_start_restarted(
    server: &RunningServer,
    fake: &Path,
    req_1_log: &Path,
    req_2_log: &Path,
    pid_2_log: &Path,
) {
    let args_2 = args_vec(&[
        "--models",
        MODEL_PAIR_ARG,
        "--load-session",
        "--turn-script",
        "end-turn",
        "--request-log",
        &path_text(req_2_log),
        "--prompt-pid-log",
        &path_text(pid_2_log),
    ]);
    save_settings_wait_status(
        server,
        "cmd-agent-2",
        &AgentSettingsSpec::enabled(fake, &args_2),
        PROVIDER_READY,
    );
    let proj = wait_projection(server, THREAD_ONE, "run 1 completed", |proj| {
        proj["runs"].as_array().is_some_and(|runs| {
            runs.len() == COUNT_ONE && runs[COUNT_ZERO]["status"] == RUN_COMPLETED
        })
    });
    assert_eq!(proj["runs"][COUNT_ZERO]["status"], RUN_COMPLETED);
    assert!(count_log_line(req_1_log, REQ_SET_CONFIG) >= COUNT_ONE);
    assert_eq!(count_log_line(req_1_log, REQ_SESSION_PROMPT), COUNT_ZERO);
    assert!(count_log_line(req_2_log, REQ_SESSION_PROMPT) >= COUNT_ONE);
    assert!(!read_pid_log(pid_2_log).is_empty());
}

fn gated_set_config_args(arrived: &Path, gate: &Path, req: &Path, pid: &Path) -> Vec<String> {
    args_vec(&[
        "--models",
        MODEL_PAIR_ARG,
        "--set-config-arrived",
        &path_text(arrived),
        "--set-config-wait-for",
        &path_text(gate),
        "--turn-script",
        "end-turn",
        "--request-log",
        &path_text(req),
        "--prompt-pid-log",
        &path_text(pid),
    ])
}

#[test]
fn spec05_b207_b128_unfinished_turn_start_begins_again_with_new_settings() {
    let home = TempHome::new("settings-turn-start");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let arrived = home.path.join("set-config-arrived");
    let gate = home.path.join("set-config-gate");
    let (req_1_log, pid_1_log) = (home.path.join("req-log-1"), home.path.join("pid-log-1"));
    let (req_2_log, pid_2_log) = (home.path.join("req-log-2"), home.path.join("pid-log-2"));
    let server = RunningServer::start(&home);
    let args_1 = gated_set_config_args(&arrived, &gate, &req_1_log, &pid_1_log);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    create_thread(
        &server,
        "cmd-t1",
        THREAD_ONE,
        THREAD_ONE_TITLE,
        MODEL_B,
        MODE_UNRESTRICTED,
    );
    send_message(
        &server,
        "cmd-m1",
        THREAD_ONE,
        "m-1",
        "start turn",
        DELIVERY_AUTOMATIC,
    );
    wait_path_exists(&arrived, "set config arrived marker");
    verify_turn_start_restarted(&server, &fake, &req_1_log, &req_2_log, &pid_2_log);
    server.stop_in_order();
}

fn run_turn_expect_completed_count(
    server: &RunningServer,
    command_id: &str,
    message_id: &str,
    expected_completed: usize,
) {
    send_message(
        server,
        command_id,
        THREAD_ONE,
        message_id,
        "check env",
        DELIVERY_AUTOMATIC,
    );
    wait_completed_count(server, THREAD_ONE, expected_completed);
}

fn check_plain_env_change(
    server: &RunningServer,
    fake: &Path,
    args: &[String],
    pid_log: &Path,
    env_log: &Path,
    pid_1: u32,
) -> u32 {
    let env_same = vec![
        env_var(TEST_VAR_NAME, TEST_VAR_V1, false, false),
        env_var(SECRET_VAR_NAME, "", true, true),
    ];
    save_settings_wait_status(
        server,
        "cmd-agent-redacted",
        &AgentSettingsSpec::enabled(fake, args).with_env(env_same),
        PROVIDER_READY,
    );
    assert!(process_alive(pid_1));
    let env_v2 = vec![
        env_var(TEST_VAR_NAME, TEST_VAR_V2, false, false),
        env_var(SECRET_VAR_NAME, "", true, true),
    ];
    save_settings_wait_status(
        server,
        "cmd-agent-v2",
        &AgentSettingsSpec::enabled(fake, args).with_env(env_v2),
        PROVIDER_READY,
    );
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    run_turn_expect_completed_count(server, "cmd-m2", "m-2", COUNT_TWO);
    let pid_2 = wait_pid_log_len(pid_log, COUNT_TWO)[COUNT_ONE];
    assert_ne!(pid_2, pid_1);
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
    let env_s2 = vec![
        env_var(TEST_VAR_NAME, TEST_VAR_V2, false, false),
        env_var(SECRET_VAR_NAME, SECRET_VAR_S2, true, false),
    ];
    save_settings_wait_status(
        server,
        "cmd-agent-s2",
        &AgentSettingsSpec::enabled(fake, args).with_env(env_s2),
        PROVIDER_READY,
    );
    assert!(wait_process_gone(pid_2, WAIT_TIMEOUT));
    run_turn_expect_completed_count(server, "cmd-m3", "m-3", COUNT_THREE);
    let pid_3 = wait_pid_log_len(pid_log, COUNT_THREE)[COUNT_TWO];
    assert_ne!(pid_3, pid_2);
    let copy_exe = copy_fake_agent(&home.path);
    let env_keep = vec![
        env_var(TEST_VAR_NAME, TEST_VAR_V2, false, false),
        env_var(SECRET_VAR_NAME, "", true, true),
    ];
    save_settings_wait_status(
        server,
        "cmd-agent-exe",
        &AgentSettingsSpec::enabled(&copy_exe, args).with_env(env_keep),
        PROVIDER_READY,
    );
    assert!(wait_process_gone(pid_3, WAIT_TIMEOUT));
    run_turn_expect_completed_count(server, "cmd-m4", "m-4", COUNT_FOUR);
    let pid_4 = wait_pid_log_len(pid_log, COUNT_FOUR)[COUNT_THREE];
    assert_ne!(pid_4, pid_3);
}

#[test]
fn spec05_b206_program_and_variable_changes_close_live_worker() {
    let home = TempHome::new("settings-env-program");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let pid_log = home.path.join("pid-log-1");
    let env_log = home.path.join("env-log");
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
    let env_1 = vec![
        env_var(TEST_VAR_NAME, TEST_VAR_V1, false, false),
        env_var(SECRET_VAR_NAME, SECRET_VAR_S1, true, false),
    ];
    save_settings_wait_status(
        &server,
        "cmd-agent-1",
        &AgentSettingsSpec::enabled(&fake, &args).with_env(env_1),
        PROVIDER_READY,
    );
    server.create_project(&workspace);
    create_thread(
        &server,
        "cmd-t1",
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    run_turn_expect_completed_count(&server, "cmd-m1", "m-1", COUNT_ONE);
    let pid_1 = wait_pid_log_len(&pid_log, COUNT_ONE)[COUNT_ZERO];
    assert!(log_lines(&env_log).iter().any(|l| l == EXPECTED_ENV_V1));
    let pid_2 = check_plain_env_change(&server, &fake, &args, &pid_log, &env_log, pid_1);
    check_secret_and_program_changes(&server, &home, &fake, &args, &pid_log, pid_2);
    server.stop_in_order();
}
