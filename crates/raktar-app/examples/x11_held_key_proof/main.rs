//! Real X11 held-key check runner for issue #624.
//! Verifies in a real Xvfb window with a real server and fake agent:
//! 1. Held letter and Space still repeat in the composer.
//!    Control: held letter 'a' across Tab with Tab repeat off proves X11 repeat survives Tab.
//! 2. Held Return across a Mode popup focus change to composer does not send.
//! 3. Store check: held Return on a waiting approval gives one decline and one send
//!    (widget test x11_held_return_in_composer_sends_once_with_no_repeat_notices proves B36 notices).
//! 4. Held Space moved onto Approve via Tab with Tab repeat off gives zero approvals,
//!    and a fresh Space press then approves once.

mod cases;
mod driver;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use cases::{
    ProofReport, check_held_after_focus_change, check_held_letter_and_space_repeat,
    check_held_return_on_waiting_approval, check_held_space_moved_to_approve,
    check_tab_repeat_control,
};
use driver::{StoreCounts, X11Driver, seed_state_home};

const WINDOW_WAIT_SECONDS: u64 = 30;
const INITIAL_SETTLE_MS: u64 = 1500;
const POLL_MILLIS: u64 = 100;
const SHUTDOWN_WAIT_MILLIS: u64 = 3000;
const APP_STATE_SUBDIR: &str = "raktar-code";
const REPORT_FILE_NAME: &str = "x11-held-key-report.txt";
const XSET_FILE_NAME: &str = "x11-held-key-xset.txt";
const APP_LOG_NAME: &str = "x11-held-key-app.log";

pub(crate) struct ProofConfig {
    pub display: String,
    pub app_bin: PathBuf,
    pub server_bin: PathBuf,
    pub fake_agent_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
    pub summary_file: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("x11_held_key_proof error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run_main() -> Result<(), String> {
    let config = parse_args(env::args().skip(1))?;
    let logs_dir = config.out_dir.join("logs");
    let xdg_dir = config.work_dir.join("xdg");
    let state_home = xdg_dir.join(APP_STATE_SUBDIR);
    let project_dir = config.work_dir.join("project");
    fs::create_dir_all(&logs_dir).map_err(|err| format!("create logs dir: {err}"))?;
    fs::create_dir_all(&state_home).map_err(|err| format!("create state home: {err}"))?;
    fs::create_dir_all(&project_dir).map_err(|err| format!("create project dir: {err}"))?;

    let mut report = ProofReport::new();
    let x11 = X11Driver::new(config.display.clone());
    record_xset_state(&x11, &config.out_dir, &mut report)?;

    seed_state_home(
        &config.server_bin,
        &config.fake_agent_bin,
        &state_home,
        &project_dir,
    )?;
    report.note("Seeded state home with ready fake agent and one project.");

    let mut app_child = launch_app(&config, &xdg_dir, &logs_dir)?;
    let run_result = drive_checks(&x11, &mut app_child, &state_home, &mut report);
    let stop_result = stop_app(&x11, &mut app_child);

    if let Err(err) = run_result {
        report.note(format!("FAIL: {err}"));
        if let Err(stop_err) = stop_result {
            report.note(format!("Shutdown error: {stop_err}"));
        }
        write_outputs(&config, &report)?;
        return Err(err);
    }
    stop_result?;
    report.note("PASS: all four X11 held-key checks passed.");
    write_outputs(&config, &report)
}

fn drive_checks(
    x11: &X11Driver,
    app_child: &mut Child,
    state_home: &Path,
    report: &mut ProofReport,
) -> Result<(), String> {
    let win_id = wait_for_window(x11, app_child)?;
    x11.activate_window(&win_id)?;
    thread::sleep(Duration::from_millis(INITIAL_SETTLE_MS));
    let store = StoreCounts::new(state_home.join("state.db"));
    let tab_keycode = x11.tab_keycode()?;
    report.note(format!("Detected X11 Tab keycode: {tab_keycode}."));

    check_held_letter_and_space_repeat(x11, &win_id, state_home, report)?;
    check_tab_repeat_control(x11, &win_id, state_home, tab_keycode, report)?;
    check_held_after_focus_change(x11, &win_id, state_home, &store, report)?;
    check_held_return_on_waiting_approval(x11, &win_id, &store, report)?;
    check_held_space_moved_to_approve(x11, &win_id, &store, tab_keycode, report)?;
    Ok(())
}

fn record_xset_state(
    x11: &X11Driver,
    out_dir: &Path,
    report: &mut ProofReport,
) -> Result<(), String> {
    x11.enable_auto_repeat()?;
    let xset_q = x11.query_xset()?;
    fs::write(out_dir.join(XSET_FILE_NAME), &xset_q)
        .map_err(|err| format!("write xset output: {err}"))?;
    for line in xset_q.lines() {
        let trimmed = line.trim();
        if trimmed.contains("auto repeat") || trimmed.contains("repeat delay") {
            report.note(format!("xset: {trimmed}"));
        }
    }
    Ok(())
}

fn launch_app(config: &ProofConfig, xdg_dir: &Path, logs_dir: &Path) -> Result<Child, String> {
    let app_log = fs::File::create(logs_dir.join(APP_LOG_NAME))
        .map_err(|err| format!("create app log: {err}"))?;
    let app_err = app_log
        .try_clone()
        .map_err(|err| format!("clone app log handle: {err}"))?;
    Command::new(&config.app_bin)
        .env("DISPLAY", &config.display)
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_DATA_HOME", xdg_dir)
        .env("RAKTAR_SERVER_BIN", &config.server_bin)
        .stdout(Stdio::from(app_log))
        .stderr(Stdio::from(app_err))
        .spawn()
        .map_err(|err| format!("spawn app: {err}"))
}

fn wait_for_window(x11: &X11Driver, child: &mut Child) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(WINDOW_WAIT_SECONDS);
    let pid = child.id();
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("app exited before opening window: {status}"));
        }
        if let Some(win_id) = x11.find_window_for_pid(pid)? {
            return Ok(win_id);
        }
        thread::sleep(Duration::from_millis(POLL_MILLIS));
    }
    Err("timed out waiting for app X11 window".to_string())
}

fn stop_app(x11: &X11Driver, child: &mut Child) -> Result<(), String> {
    let close_err = x11.key("alt+F4").err();
    let deadline = Instant::now() + Duration::from_millis(SHUTDOWN_WAIT_MILLIS);
    while Instant::now() < deadline {
        if child
            .try_wait()
            .map_err(|err| format!("poll app exit: {err}"))?
            .is_some()
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_MILLIS));
    }
    child.kill().map_err(|err| format!("kill app: {err}"))?;
    child
        .wait()
        .map_err(|err| format!("wait app exit: {err}"))?;
    if let Some(err) = close_err {
        return Err(format!("close app window: {err}"));
    }
    Ok(())
}

fn write_outputs(config: &ProofConfig, report: &ProofReport) -> Result<(), String> {
    let body = report.render();
    fs::write(config.out_dir.join(REPORT_FILE_NAME), &body)
        .map_err(|err| format!("write proof report: {err}"))?;
    if let Some(summary_path) = &config.summary_file {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(summary_path)
            .map_err(|err| format!("open summary file: {err}"))?;
        writeln!(file, "\n## X11 held-key check\n\n```text\n{body}```")
            .map_err(|err| format!("append summary: {err}"))?;
    }
    println!("{body}");
    Ok(())
}

fn parse_args<I>(mut args: I) -> Result<ProofConfig, String>
where
    I: Iterator<Item = String>,
{
    let mut display = None;
    let mut app_bin = None;
    let mut server_bin = None;
    let mut fake_agent_bin = None;
    let mut out_dir = None;
    let mut work_dir = None;
    let mut summary_file = None;
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--display" => display = Some(value),
            "--app-bin" => app_bin = Some(PathBuf::from(value)),
            "--server-bin" => server_bin = Some(PathBuf::from(value)),
            "--fake-agent-bin" => fake_agent_bin = Some(PathBuf::from(value)),
            "--out-dir" => out_dir = Some(PathBuf::from(value)),
            "--work-dir" => work_dir = Some(PathBuf::from(value)),
            "--summary-file" => summary_file = Some(PathBuf::from(value)),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(ProofConfig {
        display: display.ok_or_else(|| "missing --display".to_string())?,
        app_bin: app_bin.ok_or_else(|| "missing --app-bin".to_string())?,
        server_bin: server_bin.ok_or_else(|| "missing --server-bin".to_string())?,
        fake_agent_bin: fake_agent_bin.ok_or_else(|| "missing --fake-agent-bin".to_string())?,
        out_dir: out_dir.ok_or_else(|| "missing --out-dir".to_string())?,
        work_dir: work_dir.ok_or_else(|| "missing --work-dir".to_string())?,
        summary_file,
    })
}
