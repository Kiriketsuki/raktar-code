//! Linux 305 second quiet connection proof reusing the walk setup and fake agent answer turn.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use crate::backend_proc::find_leftover_pids;
use crate::walk_lifecycle::{
    check_logs_clean, copy_server_logs, launch_and_wait, step5_close_and_verify,
};
use crate::walk_steps::{
    WalkConfig, WalkReport, prepare_env, step_configure_fake_agent, step1_add_project,
    step2_send_answer,
};

const QUIET_WAIT_SECONDS: &str = "305";
const QUIET_SAMPLE_SECONDS: &str = "5";
const QUIET_STABLE_SECONDS: &str = "10";
const SERVER_PID_WAIT_SECONDS: u64 = 15;
const SERVER_PID_POLL_MS: u64 = 250;

pub fn run_quiet_wait_walk(cfg: &WalkConfig, check_views_bin: &Path) -> WalkReport {
    let mut report = WalkReport::new();
    let env = match prepare_env(cfg, "x11-quiet") {
        Ok(env) => env,
        Err(msg) => {
            report.fail(format!("Linux quiet wait setup failed: {msg}"));
            return report;
        }
    };
    report.note("## Quiet connection wait (02 B168 to B170, 14 B3, B139 to B141)");
    let Ok((mut child, win)) =
        launch_and_wait(cfg, &env, "quiet", Some(&env.fake_path), &mut report)
    else {
        return report;
    };
    let app_pid = child.id();
    let connected = step_configure_fake_agent(cfg, &env, &win, app_pid, &mut report)
        && step1_add_project(cfg, &env, &win, app_pid, &mut report);
    if connected {
        run_quiet_wait_body(cfg, &env, &win, app_pid, check_views_bin, &mut report);
    }
    step5_close_and_verify(cfg, &env, &win, &mut child, app_pid, "quiet", &mut report);
    check_logs_clean(&env, &mut report);
    copy_server_logs(&env, &mut report);
    report
}

fn run_quiet_wait_body(
    cfg: &WalkConfig,
    env: &crate::walk_steps::WalkEnv,
    win: &crate::backend::WindowInfo,
    app_pid: u32,
    check_views_bin: &Path,
    report: &mut WalkReport,
) {
    let server_pid = match wait_for_single_server_pid(app_pid, &cfg.server_bin) {
        Ok(pid) => pid,
        Err(msg) => {
            report.fail(format!("Linux quiet wait: {msg}"));
            return;
        }
    };
    let trace_file = env.log_dir.join("linux-quiet-wait-trace.txt");
    let kept_file = cfg.work_dir.join("linux-quiet-kept-socket.txt");
    let wait_ok = invoke_quiet_wait_check(
        check_views_bin,
        app_pid,
        server_pid,
        &env.state_home.join("logs"),
        &trace_file,
        &kept_file,
        report,
    );
    if !wait_ok {
        return;
    }
    if step2_send_answer(cfg, env, win, app_pid, report) {
        invoke_kept_socket_check(check_views_bin, app_pid, server_pid, &kept_file, report);
    }
}

fn wait_for_single_server_pid(app_pid: u32, server_bin: &Path) -> Result<u32, String> {
    let real_server = fs::canonicalize(server_bin).unwrap_or_else(|_| server_bin.to_path_buf());
    let server_text = real_server.display().to_string();
    let deadline = Instant::now() + Duration::from_secs(SERVER_PID_WAIT_SECONDS);
    loop {
        let found: Vec<u32> = find_leftover_pids(app_pid, std::slice::from_ref(&real_server))
            .into_iter()
            .filter(|(_, label)| label == &server_text)
            .map(|(pid, _)| pid)
            .collect();
        if found.len() == 1 {
            return Ok(found[0]);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "expected 1 local server process, found {}",
                found.len()
            ));
        }
        thread::sleep(Duration::from_millis(SERVER_PID_POLL_MS));
    }
}

fn invoke_quiet_wait_check(
    check_views_bin: &Path,
    app_pid: u32,
    server_pid: u32,
    log_dir: &Path,
    trace_file: &Path,
    kept_file: &Path,
    report: &mut WalkReport,
) -> bool {
    let output = Command::new(check_views_bin)
        .args([
            "quiet-wait",
            "--app-pid",
            &app_pid.to_string(),
            "--server-pid",
            &server_pid.to_string(),
            "--wait-seconds",
            QUIET_WAIT_SECONDS,
            "--sample-seconds",
            QUIET_SAMPLE_SECONDS,
            "--stable-seconds",
            QUIET_STABLE_SECONDS,
            "--log-dir",
            &log_dir.to_string_lossy(),
            "--report-file",
            &trace_file.to_string_lossy(),
            "--kept-socket-file",
            &kept_file.to_string_lossy(),
        ])
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            report.note(format!("- Linux quiet wait result: {line}."));
            true
        }
        Ok(out) => {
            let line = combine_output(&out.stdout, &out.stderr);
            report.fail(format!(
                "Linux quiet wait: quiet-wait check failed ({line})."
            ));
            false
        }
        Err(err) => {
            report.fail(format!("Linux quiet wait: could not run quiet-wait: {err}"));
            false
        }
    }
}

fn invoke_kept_socket_check(
    check_views_bin: &Path,
    app_pid: u32,
    server_pid: u32,
    kept_file: &Path,
    report: &mut WalkReport,
) {
    let output = Command::new(check_views_bin)
        .args([
            "quiet-wait-kept",
            "--app-pid",
            &app_pid.to_string(),
            "--server-pid",
            &server_pid.to_string(),
            "--kept-socket-file",
            &kept_file.to_string_lossy(),
        ])
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            report.note(format!("- Linux quiet wait post-action socket: {line}."));
        }
        Ok(out) => {
            let line = combine_output(&out.stdout, &out.stderr);
            report.fail(format!(
                "Linux quiet wait: kept socket missing after answer turn ({line})."
            ));
        }
        Err(err) => {
            report.fail(format!(
                "Linux quiet wait: could not run quiet-wait-kept: {err}"
            ));
        }
    }
}

fn combine_output(stdout: &[u8], stderr: &[u8]) -> String {
    let out = String::from_utf8_lossy(stdout).trim().to_string();
    let err = String::from_utf8_lossy(stderr).trim().to_string();
    match (out.is_empty(), err.is_empty()) {
        (false, true) => out,
        (true, false) => err,
        (false, false) => format!("{out} | {err}"),
        (true, true) => "no output".to_string(),
    }
}
