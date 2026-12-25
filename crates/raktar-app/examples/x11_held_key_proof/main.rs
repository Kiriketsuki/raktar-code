//! Real X11 held-key proof driver for issue #624.
//! Starts the desktop app under Xvfb with a real server and fake agent,
//! drives held keys with xdotool, and reports the GPUI events and store outcomes.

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
    ProofReport, run_case_0_pure_hold, run_case_1_space_to_approve, run_case_2_long_press_approve,
    run_case_3_enter_to_send, trigger_approval_turn,
};
use driver::{ProofTrace, StoreCounts, X11Driver, seed_state_home};

const WINDOW_WAIT_SECONDS: u64 = 30;
const COMPOSER_WAIT_SECONDS: u64 = 30;
const POLL_MILLIS: u64 = 100;
const SHUTDOWN_WAIT_MILLIS: u64 = 3000;
const APP_STATE_SUBDIR: &str = "raktar-code";
const PROOF_LOG_NAME: &str = "x11-held-key-events.log";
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

    let proof_log_path = config.out_dir.join(PROOF_LOG_NAME);
    let _ = fs::remove_file(&proof_log_path);
    let mut app_child = launch_app(&config, &xdg_dir, &proof_log_path, &logs_dir)?;
    let run_result = drive_proof(
        &x11,
        &mut app_child,
        &proof_log_path,
        &state_home,
        &mut report,
    );
    stop_app(&x11, &mut app_child);

    if let Err(err) = run_result {
        report.note(format!("Driver stopped early: {err}"));
        write_outputs(&config, &report)?;
        return Err(err);
    }
    write_outputs(&config, &report)
}

fn drive_proof(
    x11: &X11Driver,
    app_child: &mut Child,
    proof_log_path: &Path,
    state_home: &Path,
    report: &mut ProofReport,
) -> Result<(), String> {
    let win_id = wait_for_window(x11, app_child)?;
    x11.activate_window(&win_id)?;
    let mut trace = ProofTrace::new(proof_log_path.to_path_buf());
    wait_for_composer_tag(&mut trace, app_child)?;
    let store = StoreCounts::new(state_home.join("state.db"));

    run_case_0_pure_hold(x11, &win_id, &mut trace, report)?;
    trigger_approval_turn(x11, &win_id, &mut trace, &store, "first", report)?;
    run_case_1_space_to_approve(x11, &win_id, &mut trace, &store, report)?;
    run_case_2_long_press_approve(x11, &win_id, &mut trace, &store, report)?;
    run_case_3_enter_to_send(x11, &win_id, &mut trace, &store, report)?;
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

fn launch_app(
    config: &ProofConfig,
    xdg_dir: &Path,
    proof_log_path: &Path,
    logs_dir: &Path,
) -> Result<Child, String> {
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
        .env("RAKTAR_X11_KEY_PROOF_LOG", proof_log_path)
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

fn wait_for_composer_tag(trace: &mut ProofTrace, child: &mut Child) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(COMPOSER_WAIT_SECONDS);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("app exited before composer rendered: {status}"));
        }
        trace.refresh()?;
        if trace.tag_focus("composer").is_some() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_MILLIS));
    }
    Err("timed out waiting for composer focus tag in proof log".to_string())
}

fn stop_app(x11: &X11Driver, child: &mut Child) {
    let _ = x11.key("alt+F4");
    let deadline = Instant::now() + Duration::from_millis(SHUTDOWN_WAIT_MILLIS);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(Duration::from_millis(POLL_MILLIS));
    }
    let _ = child.kill();
    let _ = child.wait();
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
        writeln!(file, "\n## X11 held-key proof\n\n```text\n{body}```")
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
