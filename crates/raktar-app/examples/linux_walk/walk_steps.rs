//! Full Linux desktop walk (steps 1 to 4 + orchestration of steps 5 to 6 and open points 7 to 9).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use raktar_app::preferences::ClockFormat;

use crate::backend::{DisplayBackend, Key, WindowInfo};
use crate::checks::check_welcome;
use crate::load_png;
use crate::picture_checks::{
    check_settings_closed_to_welcome_or_workspace, check_settings_closed_to_workspace,
    theme_control_points,
};
use crate::store_probe::{
    check_agent_ready, check_answer_completed, check_approval_resolved,
    check_device_preferences_json, check_draft_text_json, check_pending_approval,
    check_permission_mode, check_project_added, check_run_stopped, check_run_waiting,
    read_text_file,
};
use crate::walk_lifecycle::{
    check_logs_clean, click_hovered_control, copy_server_logs, launch_and_wait,
    step5_close_and_verify, step6_restart_and_second_start, wait_picture_diff, wait_settings_modal,
    wait_store, wait_timeline_diff, wait_until, wait_workspace_diff,
};
use crate::walk_open_points::{
    create_fake_xdg_open, run_clipboard_checks, run_link_opener_check, run_missing_opener_check,
    verify_clipboard_after_exit,
};
use crate::window_checks::find_add_project_button;

pub const STATE_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_READY_TIMEOUT: Duration = Duration::from_secs(45);
pub const MIN_DIFF_PCT: f64 = 0.20;
const STEP3_MIN_DIFF_PCT: f64 = 0.05;
pub const APPROVAL_YES_TEXT: &str = "You said yes.";
pub const APPROVAL_NO_TEXT: &str = "You said no.";
const PERSIST_CLIP_TEXT: &str = "persist-after-close-704";

pub struct WalkConfig {
    pub backend: DisplayBackend,
    pub app_bin: PathBuf,
    pub server_bin: PathBuf,
    pub fake_agent_bin: PathBuf,
    pub out_dir: PathBuf,
    pub work_dir: PathBuf,
}

#[derive(Default)]
pub struct WalkReport {
    pub summary: Vec<String>,
    pub failures: Vec<String>,
    pub stdio_logs: Vec<PathBuf>,
}

impl WalkReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_stdio_logs(&mut self, stdout: PathBuf, stderr: PathBuf) {
        self.stdio_logs.push(stdout);
        self.stdio_logs.push(stderr);
    }

    pub fn note(&mut self, line: impl Into<String>) {
        self.summary.push(line.into());
    }

    pub fn fail(&mut self, line: impl Into<String>) {
        let msg = line.into();
        self.summary.push(format!("- FAIL: {msg}"));
        self.failures.push(msg);
    }
}

pub struct WalkEnv {
    pub tag: String,
    pub data_home: PathBuf,
    pub state_home: PathBuf,
    pub project_dir: PathBuf,
    pub sessions_dir: PathBuf,
    pub log_dir: PathBuf,
    pub url_capture: PathBuf,
    pub fake_path: String,
    pub empty_path: String,
    pub real_targets: Vec<PathBuf>,
}

pub fn run_walk(cfg: &WalkConfig) -> WalkReport {
    let mut report = WalkReport::new();
    let env = match prepare_env(cfg, cfg.backend.kind().tag()) {
        Ok(env) => env,
        Err(msg) => {
            report.fail(format!("walk setup failed: {msg}"));
            return report;
        }
    };
    report.note(format!(
        "## {} walk (steps 1 to 6 + open points 7 to 9)",
        env.tag
    ));
    let Ok((mut child, win)) =
        launch_and_wait(cfg, &env, "walk1", Some(&env.fake_path), &mut report)
    else {
        return report;
    };
    let pid = child.id();
    if step_configure_fake_agent(cfg, &env, &win, pid, &mut report)
        && step1_add_project(cfg, &env, &win, pid, &mut report)
        && step2_send_answer(cfg, &env, &win, pid, &mut report)
    {
        run_clipboard_checks(cfg, &env, &win, pid, &mut report);
        run_link_opener_check(cfg, &env, &win, pid, &mut report);
        step3_approve_decline_stop(cfg, &env, &win, pid, &mut report);
        step4_settings_change(cfg, &env, &win, pid, &mut report);
        prepare_after_exit_clipboard(cfg, &env, &win, pid, &mut report);
    }
    step5_close_and_verify(cfg, &env, &win, &mut child, pid, "walk1", &mut report);
    verify_clipboard_after_exit(cfg, &env, PERSIST_CLIP_TEXT, &mut report);
    step6_restart_and_second_start(cfg, &env, &mut report);
    run_missing_opener_check(cfg, &env, &mut report);
    check_logs_clean(&env, &mut report);
    copy_server_logs(&env, &mut report);
    report
}

pub(crate) fn prepare_env(cfg: &WalkConfig, tag: &str) -> Result<WalkEnv, String> {
    let tag = tag.to_string();
    let root = cfg.work_dir.join(format!("{tag}-walk"));
    let data_home = root.join("data");
    let state_home = data_home.join("raktar-code");
    let project_dir = root.join("project");
    let sessions_dir = root.join("sessions");
    let fake_bin_dir = root.join("fake-bin");
    let empty_bin_dir = root.join("empty-bin");
    let url_capture = root.join("opened-urls.txt");
    let log_dir = cfg.out_dir.join("logs");
    for dir in [
        &data_home,
        &project_dir,
        &sessions_dir,
        &fake_bin_dir,
        &empty_bin_dir,
        &log_dir,
    ] {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    }
    create_fake_xdg_open(&fake_bin_dir, &url_capture)?;
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let fake_path = format!("{}:{orig_path}", fake_bin_dir.display());
    let empty_path = empty_bin_dir.display().to_string();
    let real_targets = vec![
        fs::canonicalize(&cfg.server_bin).unwrap_or_else(|_| cfg.server_bin.clone()),
        fs::canonicalize(&cfg.fake_agent_bin).unwrap_or_else(|_| cfg.fake_agent_bin.clone()),
    ];
    Ok(WalkEnv {
        tag,
        data_home,
        state_home,
        project_dir,
        sessions_dir,
        log_dir,
        url_capture,
        fake_path,
        empty_path,
        real_targets,
    })
}

pub(crate) fn step_configure_fake_agent(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let welcome_png = cfg.out_dir.join(format!("{}-walk-welcome.png", env.tag));
    let btn0 = wait_until("welcome gate ready", STATE_TIMEOUT, || {
        cfg.backend.screenshot(&welcome_png)?;
        let img = load_png(&welcome_png)?;
        let rep = check_welcome(&img, win.rect).map_err(|e| e.to_string())?;
        if !rep.ok {
            return Err(rep.format_status_line());
        }
        rep.button_centers
            .first()
            .copied()
            .ok_or_else(|| "welcome gate has no first button".to_string())
    });
    let btn_pt = match btn0 {
        Ok(pt) => pt,
        Err(err) => {
            report.fail(format!("{} welcome: {err}", env.tag));
            return false;
        }
    };
    let hover_png = cfg
        .out_dir
        .join(format!("{}-walk-welcome-hover.png", env.tag));
    if let Err(e) = click_hovered_control(cfg, win, pid, btn_pt, &hover_png) {
        report.fail(format!("{} click Configure agent failed: {e}", env.tag));
        return false;
    }
    configure_providers_modal(cfg, env, win, pid, report)
}

fn configure_providers_modal(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let providers_png = cfg.out_dir.join(format!("{}-walk-providers.png", env.tag));
    if let Err(e) = wait_settings_modal(cfg, win, &providers_png) {
        report.fail(format!("{} Providers modal did not open: {e}", env.tag));
        return false;
    }
    let fake_exec = cfg.fake_agent_bin.to_string_lossy().into_owned();
    let by_hand_arg = format!("--by-hand={}", env.sessions_dir.display());
    if let Err(e) = fill_providers_form(cfg, win, pid, &fake_exec, &by_hand_arg) {
        report.fail(format!("{} fill Providers form failed: {e}", env.tag));
        return false;
    }
    if let Err(e) = wait_store(
        &env.state_home,
        "agent ready",
        AGENT_READY_TIMEOUT,
        |snap| check_agent_ready(snap, &fake_exec, &by_hand_arg),
    ) {
        report.fail(format!("{} fake agent did not become ready: {e}", env.tag));
        return false;
    }
    if let Err(e) = cfg.backend.screenshot(&providers_png) {
        report.fail(format!("{} providers screenshot failed: {e}", env.tag));
        return false;
    }
    close_providers_and_enter_home(cfg, env, win, pid, report)
}

fn close_providers_and_enter_home(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let ready_png = cfg
        .out_dir
        .join(format!("{}-walk-welcome-ready.png", env.tag));
    if let Err(e) = close_settings_once(
        cfg,
        win,
        pid,
        &ready_png,
        check_settings_closed_to_welcome_or_workspace,
    ) {
        report.fail(format!("{} close Providers modal failed: {e}", env.tag));
        return false;
    }
    let img = match load_png(&ready_png) {
        Ok(img) => img,
        Err(e) => {
            report.fail(format!(
                "{} load welcome ready picture failed: {e}",
                env.tag
            ));
            return false;
        }
    };
    let already_home = find_add_project_button(&img, win.rect).is_ok_and(|rep| rep.ok);
    if !already_home && let Err(e) = cfg.backend.send_key(win, pid, Key::Return) {
        report.fail(format!("{} press Start primary failed: {e}", env.tag));
        return false;
    }
    report.note(format!(
        "- {} fake agent ready and welcome gate passed.",
        env.tag
    ));
    true
}

fn close_settings_once(
    cfg: &WalkConfig,
    win: &WindowInfo,
    pid: u32,
    closed_png: &Path,
    verify: fn(&crate::image::RgbImage, crate::image::WindowRect) -> Result<(), String>,
) -> Result<(), String> {
    cfg.backend.send_key(win, pid, Key::Escape)?;
    wait_until("settings closed", STATE_TIMEOUT, || {
        cfg.backend.screenshot(closed_png)?;
        let img = load_png(closed_png)?;
        verify(&img, win.rect)
    })
}

/// Fill Providers directly without Settings search so one Escape closes the modal.
fn fill_providers_form(
    cfg: &WalkConfig,
    win: &WindowInfo,
    pid: u32,
    fake_exec: &str,
    by_hand_arg: &str,
) -> Result<(), String> {
    // From initial modal focus, Shift+Tab x3 lands on Executable (before Add argument and Add variable).
    cfg.backend.send_key(win, pid, Key::ShiftTab)?;
    cfg.backend.send_key(win, pid, Key::ShiftTab)?;
    cfg.backend.send_key(win, pid, Key::ShiftTab)?;
    cfg.backend.send_key(win, pid, Key::CtrlA)?;
    cfg.backend.type_text(win, pid, fake_exec)?;
    cfg.backend.send_key(win, pid, Key::Return)?;
    cfg.backend.send_key(win, pid, Key::Tab)?;
    cfg.backend.send_key(win, pid, Key::Return)?;
    cfg.backend.send_key(win, pid, Key::ShiftTab)?;
    cfg.backend.send_key(win, pid, Key::ShiftTab)?;
    cfg.backend.type_text(win, pid, by_hand_arg)?;
    cfg.backend.send_key(win, pid, Key::Return)?;
    Ok(())
}

pub(crate) fn step1_add_project(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let home_png = cfg.out_dir.join(format!("{}-step1-home.png", env.tag));
    let add_btn = wait_until("Add project button", STATE_TIMEOUT, || {
        cfg.backend.screenshot(&home_png)?;
        let img = load_png(&home_png)?;
        let rep = find_add_project_button(&img, win.rect).map_err(|e| e.to_string())?;
        rep.center
            .ok_or_else(|| rep.format_status_line("add_project"))
    });
    let add_pt = match add_btn {
        Ok(pt) => pt,
        Err(err) => {
            report.fail(format!("{} step 1: {err}", env.tag));
            return false;
        }
    };
    submit_add_project_path(cfg, env, win, pid, &home_png, add_pt, report)
}

fn submit_add_project_path(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    home_png: &Path,
    add_pt: (u32, u32),
    report: &mut WalkReport,
) -> bool {
    let project_str = env.project_dir.to_string_lossy().into_owned();
    let hover_png = cfg.out_dir.join(format!("{}-step1-add-hover.png", env.tag));
    let panel_png = cfg
        .out_dir
        .join(format!("{}-step1-add-dialog.png", env.tag));
    let seq = (|| -> Result<(), String> {
        click_hovered_control(cfg, win, pid, add_pt, &hover_png)?;
        wait_picture_diff(cfg, win, home_png, &panel_png, 5.0)?;
        cfg.backend.send_key(win, pid, Key::CtrlA)?;
        cfg.backend.type_text(win, pid, &project_str)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        Ok(())
    })();
    if let Err(e) = seq {
        report.fail(format!("{} step 1 input failed: {e}", env.tag));
        return false;
    }
    if let Err(e) = wait_store(&env.state_home, "project added", STATE_TIMEOUT, |snap| {
        check_project_added(snap, &project_str)
    }) {
        report.fail(format!("{} step 1 store proof failed: {e}", env.tag));
        return false;
    }
    let after_png = cfg
        .out_dir
        .join(format!("{}-step1-project-added.png", env.tag));
    if let Err(e) = wait_workspace_diff(cfg, win, &panel_png, &after_png, 5.0) {
        report.fail(format!(
            "{} step 1 dialog close picture failed: {e}",
            env.tag
        ));
        return false;
    }
    report.note(format!(
        "- {} step 1 passed: project added by typed path (picture + state.db).",
        env.tag
    ));
    true
}

pub(crate) fn step2_send_answer(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let before_png = cfg
        .out_dir
        .join(format!("{}-step1-project-added.png", env.tag));
    let drafts_path = env.state_home.join("drafts.json");
    let send_res = (|| -> Result<(), String> {
        cfg.backend.type_text(win, pid, "answer")?;
        wait_until("draft text saved", STATE_TIMEOUT, || {
            check_draft_text_json(&read_text_file(&drafts_path)?, "answer")
        })?;
        cfg.backend.send_key(win, pid, Key::Return)
    })();
    if let Err(e) = send_res {
        report.fail(format!("{} step 2 send failed: {e}", env.tag));
        return false;
    }
    if let Err(e) = wait_store(
        &env.state_home,
        "answer completed",
        STATE_TIMEOUT,
        check_answer_completed,
    ) {
        report.fail(format!("{} step 2 store proof failed: {e}", env.tag));
        return false;
    }
    let answer_png = cfg.out_dir.join(format!("{}-step2-answer.png", env.tag));
    if let Err(e) = wait_workspace_diff(cfg, win, &before_png, &answer_png, MIN_DIFF_PCT) {
        report.fail(format!("{} step 2 picture proof failed: {e}", env.tag));
        return false;
    }
    let tag = &env.tag;
    let metrics = match crate::font_checks::wait_step2_answer_fonts(cfg, win, &answer_png) {
        Ok(m) => m,
        Err(e) => {
            report.fail(format!("{tag} step 2 font picture proof failed: {e}"));
            return false;
        }
    };
    report.note(format!(
        "- {tag} step 2 passed: thread started with fake agent and answer shown (picture + state.db, {metrics})."
    ));
    true
}

const STEP3A_CASE: ApprovalCase = ApprovalCase {
    min_count: 1,
    card_stem: "step3a-card",
    done_stem: "step3a-approved",
    shift_tabs: 2,
    decision: "approve",
    reply_text: APPROVAL_YES_TEXT,
    min_runs: 2,
    check_mode: true,
    label: "step 3a",
    summary: "request approved",
};
const STEP3B_CASE: ApprovalCase = ApprovalCase {
    min_count: 2,
    card_stem: "step3b-card",
    done_stem: "step3b-declined",
    shift_tabs: 1,
    decision: "decline",
    reply_text: APPROVAL_NO_TEXT,
    min_runs: 3,
    check_mode: false,
    label: "step 3b",
    summary: "request declined",
};

fn step3_approve_decline_stop(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let Some(mode_png) = switch_to_ask_first(cfg, env, win, pid, report) else {
        return;
    };
    let approved = step3_resolve_approval(cfg, env, win, pid, &mode_png, STEP3A_CASE, report);
    let after_a = approved.as_deref().unwrap_or(&mode_png);
    let declined = step3_resolve_approval(cfg, env, win, pid, after_a, STEP3B_CASE, report);
    let after_b = declined.as_deref().unwrap_or(after_a);
    step3c_stop_run(cfg, env, win, pid, after_b, report);
}

struct ApprovalCase {
    min_count: usize,
    card_stem: &'static str,
    done_stem: &'static str,
    shift_tabs: usize,
    decision: &'static str,
    reply_text: &'static str,
    min_runs: usize,
    check_mode: bool,
    label: &'static str,
    summary: &'static str,
}

fn step3_resolve_approval(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    before_png: &Path,
    case: ApprovalCase,
    report: &mut WalkReport,
) -> Option<PathBuf> {
    let pts = theme_control_points(win.rect);
    let card_png = send_and_wait_approval(cfg, env, win, pid, before_png, &case, report)?;
    let decide = (|| -> Result<(), String> {
        cfg.backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1)?;
        for _ in 0..case.shift_tabs {
            cfg.backend.send_key(win, pid, Key::ShiftTab)?;
        }
        cfg.backend.send_key(win, pid, Key::Return)
    })();
    if let Err(e) = decide {
        report.fail(format!("{} {} input failed: {e}", env.tag, case.label));
        return None;
    }
    let done_png = cfg
        .out_dir
        .join(format!("{}-{}.png", env.tag, case.done_stem));
    let verified = wait_store(&env.state_home, case.summary, STATE_TIMEOUT, |snap| {
        if case.check_mode {
            check_permission_mode(snap, "ask_first")?;
        }
        check_approval_resolved(snap, case.decision, case.reply_text, case.min_runs)
    })
    .and_then(|()| wait_timeline_diff(cfg, win, &card_png, &done_png, STEP3_MIN_DIFF_PCT));
    match verified {
        Ok(()) => {
            report.note(format!(
                "- {} {} passed: {} (picture + state.db).",
                env.tag, case.label, case.summary
            ));
            Some(done_png)
        }
        Err(e) => {
            report.fail(format!("{} {} failed: {e}", env.tag, case.label));
            None
        }
    }
}

fn switch_to_ask_first(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> Option<PathBuf> {
    let before_png = cfg
        .out_dir
        .join(format!("{}-step3-mode-before.png", env.tag));
    let after_png = cfg
        .out_dir
        .join(format!("{}-step3-mode-ask-first.png", env.tag));
    if let Err(e) = cfg.backend.screenshot(&before_png) {
        report.fail(format!("{} step 3 before screenshot failed: {e}", env.tag));
        return None;
    }
    let pts = theme_control_points(win.rect);
    let seq = (|| -> Result<(), String> {
        cfg.backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1)?;
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        cfg.backend.send_key(win, pid, Key::Home)?;
        cfg.backend.send_key(win, pid, Key::Return)
    })();
    if let Err(e) = seq {
        report.fail(format!("{} switch to Ask first failed: {e}", env.tag));
        return None;
    }
    // Switching mode on a started thread stages Ask first in the composer row until the next send.
    if let Err(e) = wait_workspace_diff(cfg, win, &before_png, &after_png, STEP3_MIN_DIFF_PCT) {
        report.fail(format!(
            "{} Ask first UI control did not appear: {e}",
            env.tag
        ));
        return None;
    }
    Some(after_png)
}

fn send_and_wait_approval(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    before_png: &Path,
    case: &ApprovalCase,
    report: &mut WalkReport,
) -> Option<PathBuf> {
    let pts = theme_control_points(win.rect);
    let seq = (|| -> Result<(), String> {
        cfg.backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1)?;
        cfg.backend.type_text(win, pid, "ask")?;
        cfg.backend.send_key(win, pid, Key::Return)
    })();
    if let Err(e) = seq {
        report.fail(format!("{} send ask failed: {e}", env.tag));
        return None;
    }
    let card_png = cfg
        .out_dir
        .join(format!("{}-{}.png", env.tag, case.card_stem));
    let verified = wait_store(&env.state_home, "pending approval", STATE_TIMEOUT, |snap| {
        check_pending_approval(snap, case.min_count)
    })
    .and_then(|()| wait_timeline_diff(cfg, win, before_png, &card_png, STEP3_MIN_DIFF_PCT));
    if let Err(e) = verified {
        report.fail(format!(
            "{} {} did not appear: {e}",
            env.tag, case.card_stem
        ));
        return None;
    }
    Some(card_png)
}

fn step3c_stop_run(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    before_png: &Path,
    report: &mut WalkReport,
) {
    let pts = theme_control_points(win.rect);
    let waiting_png = cfg.out_dir.join(format!("{}-step3c-waiting.png", env.tag));
    let started = cfg
        .backend
        .click(win, pid, pts.composer_center.0, pts.composer_center.1)
        .and_then(|()| cfg.backend.type_text(win, pid, "wait"))
        .and_then(|()| cfg.backend.send_key(win, pid, Key::Return))
        .and_then(|()| {
            wait_store(&env.state_home, "run waiting", STATE_TIMEOUT, |snap| {
                check_run_waiting(snap, 4)
            })
        })
        .and_then(|()| wait_timeline_diff(cfg, win, before_png, &waiting_png, STEP3_MIN_DIFF_PCT));
    if let Err(e) = started {
        report.fail(format!("{} step 3c wait run did not start: {e}", env.tag));
        return;
    }
    let stopped_png = cfg.out_dir.join(format!("{}-step3c-stopped.png", env.tag));
    let stopped = cfg
        .backend
        .send_key(win, pid, Key::Escape)
        .and_then(|()| {
            wait_store(&env.state_home, "run stopped", STATE_TIMEOUT, |snap| {
                check_run_stopped(snap, 4)
            })
        })
        .and_then(|()| {
            wait_timeline_diff(cfg, win, &waiting_png, &stopped_png, STEP3_MIN_DIFF_PCT)
        });
    match stopped {
        Ok(()) => report.note(format!(
            "- {} step 3c passed: run stopped via Escape (picture + state.db).",
            env.tag
        )),
        Err(e) => report.fail(format!("{} step 3c stop run failed: {e}", env.tag)),
    }
}

fn step4_settings_change(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let hover_png = cfg
        .out_dir
        .join(format!("{}-step4-settings-hover.png", env.tag));
    let open_png = cfg
        .out_dir
        .join(format!("{}-step4-settings-open.png", env.tag));
    let pts = theme_control_points(win.rect);
    let opened = click_hovered_control(cfg, win, pid, pts.sidebar_settings, &hover_png)
        .and_then(|()| wait_settings_modal(cfg, win, &open_png));
    if let Err(e) = opened {
        report.fail(format!(
            "{} step 4 Settings modal did not open: {e}",
            env.tag
        ));
        return;
    }
    // BasicPreferences opens by default; Tab -> Shift+Tab lands on Clock format: 24 hour.
    let seq = (|| -> Result<(), String> {
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::ShiftTab)?;
        cfg.backend.send_key(win, pid, Key::Return)
    })();
    if let Err(e) = seq {
        report.fail(format!(
            "{} step 4 change clock format failed: {e}",
            env.tag
        ));
        return;
    }
    verify_and_close_step4(cfg, env, win, pid, report);
}

fn verify_and_close_step4(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let prefs_path = env.state_home.join("device-preferences.json");
    if let Err(e) = wait_until("device-preferences 24_hour", STATE_TIMEOUT, || {
        check_device_preferences_json(&read_text_file(&prefs_path)?, ClockFormat::TwentyFourHour)
    }) {
        report.fail(format!(
            "{} step 4 preferences file check failed: {e}",
            env.tag
        ));
        return;
    }
    let changed_png = cfg
        .out_dir
        .join(format!("{}-step4-settings-changed.png", env.tag));
    if let Err(e) = cfg.backend.screenshot(&changed_png) {
        report.fail(format!("{} step 4 changed screenshot failed: {e}", env.tag));
        return;
    }
    let closed_png = cfg
        .out_dir
        .join(format!("{}-step4-settings-closed.png", env.tag));
    if let Err(e) = close_settings_once(
        cfg,
        win,
        pid,
        &closed_png,
        check_settings_closed_to_workspace,
    ) {
        report.fail(format!("{} step 4 close Settings failed: {e}", env.tag));
        return;
    }
    report.note(format!(
        "- {} step 4 passed: settings opened, clock format set to 24 hour and closed (picture + device-preferences.json).",
        env.tag
    ));
}

fn prepare_after_exit_clipboard(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let pts = theme_control_points(win.rect);
    let seq = (|| -> Result<(), String> {
        cfg.backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1)?;
        cfg.backend.send_key(win, pid, Key::CtrlA)?;
        cfg.backend.type_text(win, pid, PERSIST_CLIP_TEXT)?;
        cfg.backend.send_key(win, pid, Key::CtrlA)?;
        cfg.backend.send_key(win, pid, Key::CtrlC)?;
        cfg.backend.send_key(win, pid, Key::BackSpace)
    })();
    if let Err(e) = seq {
        report.fail(format!("{} clipboard prime input failed: {e}", env.tag));
        return;
    }
    match wait_until(
        "clipboard ready before close",
        Duration::from_secs(5),
        || {
            let got = cfg.backend.read_clipboard()?;
            if got == PERSIST_CLIP_TEXT {
                Ok(())
            } else {
                Err(format!("got clipboard len {}", got.len()))
            }
        },
    ) {
        Ok(()) => report.note(format!("- {} clipboard primed before close.", env.tag)),
        Err(e) => report.fail(format!(
            "{} clipboard prime before close failed: {e}",
            env.tag
        )),
    }
}
