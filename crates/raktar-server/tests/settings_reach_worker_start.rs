mod common;
mod conversation_support;
mod engine_support;
mod settings_reach_worker_support;

use std::path::{Path, PathBuf};

use common::process::{process_alive, wait_process_gone};
use common::{TempHome, WAIT_TIMEOUT};
use conversation_support::{RunningServer, count_log_line, thread_projection};
use engine_support::{HTTP_OK, command_response, fake_agent_path, workspace_folder};
use raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE;
use settings_reach_worker_support::{
    AgentSettingsSpec, COUNT_ONE, COUNT_TWO, COUNT_ZERO, DEFAULT_MODEL, DELIVERY_AUTOMATIC,
    DELIVERY_QUEUE, MODE_UNRESTRICTED, MODEL_B, MODEL_PAIR_ARG, REQ_SESSION_LOAD,
    REQ_SESSION_PROMPT, REQ_SET_CONFIG, RUN_COMPLETED, RUN_FAILED, RUN_QUEUED, RUN_RUNNING,
    TAG_SETTINGS_CHANGED, THREAD_ONE, THREAD_ONE_TITLE, THREAD_TWO, THREAD_TWO_TITLE, add_thread,
    args_vec, assert_failed_with_error, end_turn_args, has_error_tag_for_run, path_text,
    post_command_no_read, read_pid_log, run_by_id, save_enabled_args, send_text,
    wait_completed_count, wait_path_exists, wait_pid_log_len, wait_projection,
    wait_run_id_with_status, write_gate,
};

const RETRY_LIMIT_CHANGES: usize = 5;
const LAST_CHANGE_INDEX: usize = 4;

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
    args_vec(&[
        "--load-session",
        "--turn-script",
        "wait-cancel",
        "--ignore-cancel",
        "--prompt-pid-log",
        &path_text(pid_log),
        "--request-log",
        &path_text(req_log),
    ])
}

fn start_running_and_queued(server: &RunningServer, pid_1_log: &Path) -> (String, String, u32) {
    add_thread(
        server,
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    send_text(
        server,
        THREAD_ONE,
        "m-1",
        "first wait cancel",
        DELIVERY_AUTOMATIC,
    );
    let run_1_id = wait_run_id_with_status(server, THREAD_ONE, RUN_RUNNING);
    let pid_1 = wait_pid_log_len(pid_1_log, COUNT_ONE)[COUNT_ZERO];
    send_text(server, THREAD_ONE, "m-2", "second queued", DELIVERY_QUEUE);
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
    save_enabled_args(server, "cmd-agent-2", fake, &args_2);
    let proj = wait_projection(server, THREAD_ONE, "run 1 completed", |proj| {
        proj["runs"].as_array().is_some_and(|runs| {
            runs.len() == COUNT_ONE && runs[COUNT_ZERO]["status"] == RUN_COMPLETED
        })
    });
    assert_eq!(proj["runs"][COUNT_ZERO]["status"], RUN_COMPLETED);
    assert!(count_log_line(req_1_log, REQ_SET_CONFIG) >= COUNT_ONE);
    assert_eq!(count_log_line(req_1_log, REQ_SESSION_PROMPT), COUNT_ZERO);
    // Only one retry ran on the new settings, not five.
    assert_eq!(count_log_line(req_2_log, REQ_SET_CONFIG), COUNT_ONE);
    assert_eq!(count_log_line(req_2_log, REQ_SESSION_PROMPT), COUNT_ONE);
    assert_eq!(read_pid_log(pid_2_log).len(), COUNT_ONE);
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
    add_thread(
        &server,
        THREAD_ONE,
        THREAD_ONE_TITLE,
        MODEL_B,
        MODE_UNRESTRICTED,
    );
    send_text(&server, THREAD_ONE, "m-1", "start turn", DELIVERY_AUTOMATIC);
    wait_path_exists(&arrived, "set config arrived marker");
    verify_turn_start_restarted(&server, &fake, &req_1_log, &req_2_log, &pid_2_log);
    server.stop_in_order();
}

fn gated_model_args(arrived: &Path, gate: &Path) -> Vec<String> {
    args_vec(&[
        "--models",
        MODEL_PAIR_ARG,
        "--set-config-arrived",
        &path_text(arrived),
        "--set-config-wait-for",
        &path_text(gate),
        "--turn-script",
        "end-turn",
    ])
}

fn final_model_args() -> Vec<String> {
    args_vec(&["--models", MODEL_PAIR_ARG, "--turn-script", "end-turn"])
}

fn apply_five_changes(server: &RunningServer, fake: &Path, arrived: &[PathBuf], gate: &Path) {
    for step in COUNT_ZERO..RETRY_LIMIT_CHANGES {
        let label = format!("set config arrived {}", step + COUNT_ONE);
        wait_path_exists(&arrived[step], &label);
        let next_args = if step < LAST_CHANGE_INDEX {
            gated_model_args(&arrived[step + COUNT_ONE], gate)
        } else {
            final_model_args()
        };
        let command_id = format!("cmd-agent-next-{step}");
        save_enabled_args(server, &command_id, fake, &next_args);
    }
}

#[test]
fn spec05_b207_b128_five_settings_changes_during_start_fail_with_error_item() {
    let home = TempHome::new("settings-five-changes");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let gate = home.path.join("set-config-gate");
    let arrived: Vec<PathBuf> = (COUNT_ONE..=RETRY_LIMIT_CHANGES)
        .map(|num| home.path.join(format!("arrived-{num}")))
        .collect();
    let server = RunningServer::start(&home);
    let args_1 = gated_model_args(&arrived[COUNT_ZERO], &gate);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    add_thread(
        &server,
        THREAD_ONE,
        THREAD_ONE_TITLE,
        MODEL_B,
        MODE_UNRESTRICTED,
    );
    send_text(&server, THREAD_ONE, "m-1", "start turn", DELIVERY_AUTOMATIC);
    apply_five_changes(&server, &fake, &arrived, &gate);
    let run_1_id = wait_run_id_with_status(&server, THREAD_ONE, RUN_FAILED);
    let proj = thread_projection(server.port, &server.session, THREAD_ONE);
    assert_failed_with_error(&proj, &run_1_id);
    assert!(has_error_tag_for_run(
        &proj,
        &run_1_id,
        TAG_SETTINGS_CHANGED
    ));
    for path in &arrived {
        assert!(path.is_file());
    }
    server.stop_in_order();
}

fn gated_close_args(
    arrived: &Path,
    gate: &Path,
    replied: Option<&Path>,
    pid_log: &Path,
) -> Vec<String> {
    let mut args = args_vec(&[
        "--load-session",
        "--turn-script",
        "end-turn",
        "--close-session",
        "--close-arrived-file",
        &path_text(arrived),
        "--close-wait-for",
        &path_text(gate),
        "--prompt-pid-log",
        &path_text(pid_log),
    ]);
    if let Some(replied_path) = replied {
        args.push("--close-replied-file".to_string());
        args.push(path_text(replied_path));
    }
    args
}

fn start_thread_one_worker(server: &RunningServer, pid_log: &Path) -> u32 {
    add_thread(
        server,
        THREAD_ONE,
        THREAD_ONE_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    send_text(
        server,
        THREAD_ONE,
        "m-t1-1",
        "open worker",
        DELIVERY_AUTOMATIC,
    );
    wait_completed_count(server, THREAD_ONE, COUNT_ONE);
    let pid_1 = wait_pid_log_len(pid_log, COUNT_ONE)[COUNT_ZERO];
    assert!(process_alive(pid_1));
    pid_1
}

#[test]
fn spec05_b206_client_disconnect_after_save_still_closes_live_worker() {
    let home = TempHome::new("settings-client-drop");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let arrived = home.path.join("close-arrived");
    let gate = home.path.join("close-gate");
    let replied = home.path.join("close-replied");
    let (pid_1_log, pid_2_log) = (home.path.join("pid-log-1"), home.path.join("pid-log-2"));
    let req_2_log = home.path.join("req-log-2");
    let server = RunningServer::start(&home);
    let args_1 = gated_close_args(&arrived, &gate, Some(&replied), &pid_1_log);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    let pid_1 = start_thread_one_worker(&server, &pid_1_log);
    let new_args = end_turn_args(&pid_2_log, &req_2_log);
    let payload = AgentSettingsSpec::enabled(&fake, &new_args).to_payload();
    let stream = post_command_no_read(
        server.port,
        &server.session,
        "cmd-agent-2",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    wait_path_exists(&arrived, "close arrived marker");
    // Drop the client connection while the server awaits the slow close.
    drop(stream);
    write_gate(&gate);
    wait_path_exists(&replied, "close replied marker");
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    server.stop_in_order();
}

fn spawn_settings_save(
    port: u16,
    session: String,
    fake: PathBuf,
    new_args: Vec<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let payload = AgentSettingsSpec::enabled(&fake, &new_args).to_payload();
        let response = command_response(
            port,
            &session,
            "cmd-agent-2",
            LOCAL_AGENT_SETTINGS_UPDATE,
            payload,
        );
        assert_eq!(
            response.status,
            HTTP_OK,
            "settings save failed: {}",
            String::from_utf8_lossy(&response.body)
        );
    })
}

fn assert_thread_two_turn(
    server: &RunningServer,
    msg_id: &str,
    text: &str,
    pid_log: &Path,
    count: usize,
) -> u32 {
    send_text(server, THREAD_TWO, msg_id, text, DELIVERY_AUTOMATIC);
    wait_completed_count(server, THREAD_TWO, count);
    wait_pid_log_len(pid_log, count)[count - COUNT_ONE]
}

#[test]
fn spec05_b206_b207_turn_start_right_after_save_is_not_closed_again() {
    let home = TempHome::new("settings-save-race");
    let workspace = workspace_folder(&home);
    let fake = fake_agent_path();
    let arrived = home.path.join("close-arrived");
    let gate = home.path.join("close-gate");
    let (pid_1_log, pid_2_log) = (home.path.join("pid-log-1"), home.path.join("pid-log-2"));
    let req_2_log = home.path.join("req-log-2");
    let server = RunningServer::start(&home);
    let args_1 = gated_close_args(&arrived, &gate, None, &pid_1_log);
    save_enabled_args(&server, "cmd-agent-1", &fake, &args_1);
    server.create_project(&workspace);
    let pid_1 = start_thread_one_worker(&server, &pid_1_log);
    add_thread(
        &server,
        THREAD_TWO,
        THREAD_TWO_TITLE,
        DEFAULT_MODEL,
        MODE_UNRESTRICTED,
    );
    let new_args = end_turn_args(&pid_2_log, &req_2_log);
    let save_thread = spawn_settings_save(server.port, server.session.clone(), fake, new_args);
    wait_path_exists(&arrived, "close arrived marker");
    let pid_2 = assert_thread_two_turn(
        &server,
        "m-t2-1",
        "start on new settings",
        &pid_2_log,
        COUNT_ONE,
    );
    assert_ne!(pid_2, pid_1);
    assert!(process_alive(pid_2));
    write_gate(&gate);
    save_thread.join().expect("join settings save");
    assert!(wait_process_gone(pid_1, WAIT_TIMEOUT));
    assert!(process_alive(pid_2));
    let reused =
        assert_thread_two_turn(&server, "m-t2-2", "reuse new worker", &pid_2_log, COUNT_TWO);
    assert_eq!(reused, pid_2);
    server.stop_in_order();
}
