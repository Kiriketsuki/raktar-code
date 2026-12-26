//! Full Linux desktop walk (steps 1 to 4 + orchestration of steps 5 to 6 and open points 7 to 9).

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use raktar_app::preferences::ClockFormat;

use crate::backend::{DisplayBackend, Key, WindowInfo};
use crate::checks::check_welcome;
use crate::load_png;
use crate::picture_checks::{check_settings_open, theme_control_points};
use crate::store_probe::{
    check_agent_ready, check_answer_completed, check_approval_resolved,
    check_device_preferences_json, check_draft_text_json, check_pending_approval,
    check_permission_mode, check_project_added, check_run_stopped, check_run_waiting,
    read_text_file,
};
use crate::walk_lifecycle::{
    check_logs_clean, copy_server_logs, launch_and_wait, step5_close_and_verify,
    step6_restart_and_second_start, wait_picture_diff, wait_settings_modal, wait_store, wait_until,
};
use crate::walk_open_points::{
    create_fake_xdg_open, run_clipboard_checks, run_link_opener_check, run_missing_opener_check,
    verify_clipboard_after_exit,
};
use crate::window_checks::find_add_project_button;

pub const STATE_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_READY_TIMEOUT: Duration = Duration::from_secs(45);
const MIN_DIFF_PCT: f64 = 0.20;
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
}

impl WalkReport {
    pub fn new() -> Self {
        Self {
            summary: Vec::new(),
            failures: Vec::new(),
        }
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
    let env = match prepare_env(cfg) {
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
    copy_server_logs(&env);
    report
}

fn prepare_env(cfg: &WalkConfig) -> Result<WalkEnv, String> {
    let tag = cfg.backend.kind().tag().to_string();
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

fn step_configure_fake_agent(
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
    let (bx, by) = match btn0 {
        Ok(pt) => pt,
        Err(err) => {
            report.fail(format!("{} welcome: {err}", env.tag));
            return false;
        }
    };
    if let Err(e) = cfg.backend.click(win, pid, bx, by) {
        report.fail(format!("{} click Configure agent failed: {e}", env.tag));
        return false;
    }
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
    let _ = cfg.backend.screenshot(&providers_png);
    close_providers_and_enter_home(cfg, env, win, pid, report)
}

fn close_providers_and_enter_home(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    if let Err(e) = close_settings_modal(cfg, env, win, pid, "walk-welcome-ready") {
        report.fail(format!("{} {e}", env.tag));
        return false;
    }
    let ready_png = cfg
        .out_dir
        .join(format!("{}-walk-welcome-ready.png", env.tag));
    let already_home = load_png(&ready_png)
        .ok()
        .and_then(|img| find_add_project_button(&img, win.rect).ok())
        .is_some_and(|rep| rep.ok);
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

fn close_settings_modal(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    shot_stem: &str,
) -> Result<(), String> {
    let closed_png = cfg.out_dir.join(format!("{}-{shot_stem}.png", env.tag));
    for _ in 0..3 {
        cfg.backend.send_key(win, pid, Key::Escape)?;
        let done = wait_until("settings closed", Duration::from_secs(4), || {
            cfg.backend.screenshot(&closed_png)?;
            let img = load_png(&closed_png)?;
            if check_settings_open(&img, win.rect)?.ok {
                return Err("settings modal still open".to_string());
            }
            Ok(())
        });
        if done.is_ok() {
            return Ok(());
        }
    }
    Err("settings modal stayed open after repeated Escape presses".to_string())
}

fn fill_providers_form(
    cfg: &WalkConfig,
    win: &WindowInfo,
    pid: u32,
    fake_exec: &str,
    by_hand_arg: &str,
) -> Result<(), String> {
    cfg.backend.send_key(win, pid, Key::Tab)?;
    cfg.backend.send_key(win, pid, Key::Tab)?;
    cfg.backend.type_text(win, pid, "Executable")?;
    cfg.backend.send_key(win, pid, Key::Tab)?;
    cfg.backend.send_key(win, pid, Key::Return)?;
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

fn step1_add_project(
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
    let (ax, ay) = match add_btn {
        Ok(pt) => pt,
        Err(err) => {
            report.fail(format!("{} step 1: {err}", env.tag));
            return false;
        }
    };
    let project_str = env.project_dir.to_string_lossy().into_owned();
    let panel_png = cfg
        .out_dir
        .join(format!("{}-step1-add-dialog.png", env.tag));
    let seq = (|| -> Result<(), String> {
        cfg.backend.click(win, pid, ax, ay)?;
        wait_picture_diff(cfg, win, &home_png, &panel_png, 5.0)?;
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
    if let Err(e) = wait_picture_diff(cfg, win, &panel_png, &after_png, 5.0) {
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

fn step2_send_answer(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let before_png = cfg
        .out_dir
        .join(format!("{}-step1-project-added.png", env.tag));
    if let Err(e) = type_draft_text(cfg, env, win, pid, "answer") {
        report.fail(format!("{} step 2 type failed: {e}", env.tag));
        return false;
    }
    if let Err(e) = cfg.backend.send_key(win, pid, Key::Return) {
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
    if let Err(e) = wait_picture_diff(cfg, win, &before_png, &answer_png, MIN_DIFF_PCT) {
        report.fail(format!("{} step 2 picture proof failed: {e}", env.tag));
        return false;
    }
    report.note(format!(
        "- {} step 2 passed: thread started with fake agent and answer shown (picture + state.db).",
        env.tag
    ));
    true
}

fn step3_approve_decline_stop(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    if !switch_to_ask_first(cfg, env, win, pid, report) {
        return;
    }
    let pts = theme_control_points(win.rect);
    let _ = cfg
        .backend
        .click(win, pid, pts.composer_center.0, pts.composer_center.1);
    if send_and_wait_approval(cfg, env, win, pid, 1, "step3a-card", report) {
        let _ = cfg
            .backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::Return);
        match wait_store(
            &env.state_home,
            "approval approved",
            STATE_TIMEOUT,
            |snap| {
                check_permission_mode(snap, "ask_first")?;
                check_approval_resolved(snap, "approve", APPROVAL_YES_TEXT, 2)
            },
        ) {
            Ok(()) => {
                let _ = cfg
                    .backend
                    .screenshot(&cfg.out_dir.join(format!("{}-step3a-approved.png", env.tag)));
                report.note(format!(
                    "- {} step 3a passed: request approved (picture + state.db).",
                    env.tag
                ));
            }
            Err(e) => report.fail(format!("{} step 3a approve failed: {e}", env.tag)),
        }
    }
    let _ = cfg
        .backend
        .click(win, pid, pts.composer_center.0, pts.composer_center.1);
    if send_and_wait_approval(cfg, env, win, pid, 2, "step3b-card", report) {
        let _ = cfg
            .backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::Return);
        match wait_store(
            &env.state_home,
            "approval declined",
            STATE_TIMEOUT,
            |snap| check_approval_resolved(snap, "decline", APPROVAL_NO_TEXT, 3),
        ) {
            Ok(()) => {
                let _ = cfg
                    .backend
                    .screenshot(&cfg.out_dir.join(format!("{}-step3b-declined.png", env.tag)));
                report.note(format!(
                    "- {} step 3b passed: request declined (picture + state.db).",
                    env.tag
                ));
            }
            Err(e) => report.fail(format!("{} step 3b decline failed: {e}", env.tag)),
        }
    }
    let _ = cfg
        .backend
        .click(win, pid, pts.composer_center.0, pts.composer_center.1);
    step3c_stop_run(cfg, env, win, pid, report);
}

fn switch_to_ask_first(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) -> bool {
    let before_png = cfg
        .out_dir
        .join(format!("{}-step3-mode-before.png", env.tag));
    let after_png = cfg
        .out_dir
        .join(format!("{}-step3-mode-ask-first.png", env.tag));
    let _ = cfg.backend.screenshot(&before_png);
    let pts = theme_control_points(win.rect);
    let seq = (|| -> Result<(), String> {
        cfg.backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1)?;
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        cfg.backend.send_key(win, pid, Key::Home)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        Ok(())
    })();
    if let Err(e) = seq {
        report.fail(format!("{} switch to Ask first failed: {e}", env.tag));
        return false;
    }
    // Switching mode on a started thread stages Ask first in the composer row until the next send.
    if let Err(e) = wait_picture_diff(cfg, win, &before_png, &after_png, 0.05) {
        report.fail(format!(
            "{} Ask first UI control did not appear: {e}",
            env.tag
        ));
        return false;
    }
    true
}

fn send_and_wait_approval(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    min_count: usize,
    shot_stem: &str,
    report: &mut WalkReport,
) -> bool {
    let seq = (|| -> Result<(), String> {
        cfg.backend.type_text(win, pid, "ask")?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        Ok(())
    })();
    if let Err(e) = seq {
        report.fail(format!("{} send ask failed: {e}", env.tag));
        return false;
    }
    if let Err(e) = wait_store(&env.state_home, "pending approval", STATE_TIMEOUT, |snap| {
        check_pending_approval(snap, min_count)
    }) {
        report.fail(format!("{} {shot_stem} did not appear: {e}", env.tag));
        return false;
    }
    let _ = cfg
        .backend
        .screenshot(&cfg.out_dir.join(format!("{}-{shot_stem}.png", env.tag)));
    true
}

fn step3c_stop_run(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let seq = (|| -> Result<(), String> {
        cfg.backend.type_text(win, pid, "wait")?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        Ok(())
    })();
    if let Err(e) = seq {
        report.fail(format!("{} step 3c send wait failed: {e}", env.tag));
        return;
    }
    if let Err(e) = wait_store(&env.state_home, "run waiting", STATE_TIMEOUT, |snap| {
        check_run_waiting(snap, 4)
    }) {
        report.fail(format!("{} step 3c wait run did not start: {e}", env.tag));
        return;
    }
    let _ = cfg
        .backend
        .screenshot(&cfg.out_dir.join(format!("{}-step3c-waiting.png", env.tag)));
    let _ = cfg.backend.send_key(win, pid, Key::Escape);
    if let Err(e) = wait_store(&env.state_home, "run stopped", STATE_TIMEOUT, |snap| {
        check_run_stopped(snap, 4)
    }) {
        report.fail(format!("{} step 3c stop run failed: {e}", env.tag));
        return;
    }
    let _ = cfg
        .backend
        .screenshot(&cfg.out_dir.join(format!("{}-step3c-stopped.png", env.tag)));
    report.note(format!(
        "- {} step 3c passed: run stopped via Escape (picture + state.db).",
        env.tag
    ));
}

fn open_settings_with_retry(
    cfg: &WalkConfig,
    win: &WindowInfo,
    pid: u32,
    open_png: &std::path::Path,
) -> Result<(), String> {
    let pts = theme_control_points(win.rect);
    let mut last_err = String::new();
    for _ in 0..3 {
        cfg.backend
            .click(win, pid, pts.sidebar_settings.0, pts.sidebar_settings.1)?;
        match wait_until("settings modal open", Duration::from_secs(6), || {
            cfg.backend.screenshot(open_png)?;
            let img = load_png(open_png)?;
            let rep = check_settings_open(&img, win.rect)?;
            if rep.ok {
                Ok(())
            } else {
                Err(format!(
                    "dim={:.2} panel={:.2}",
                    rep.dim_ratio, rep.panel_ratio
                ))
            }
        }) {
            Ok(()) => return Ok(()),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

fn step4_settings_change(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let open_png = cfg
        .out_dir
        .join(format!("{}-step4-settings-open.png", env.tag));
    if let Err(e) = open_settings_with_retry(cfg, win, pid, &open_png) {
        report.fail(format!(
            "{} step 4 Settings modal did not open: {e}",
            env.tag
        ));
        return;
    }
    // BasicPreferences opens by default; Tab -> Shift+Tab lands on the last focus stop (Clock format: 24 hour).
    let seq = (|| -> Result<(), String> {
        cfg.backend.send_key(win, pid, Key::Tab)?;
        cfg.backend.send_key(win, pid, Key::ShiftTab)?;
        cfg.backend.send_key(win, pid, Key::Return)?;
        Ok(())
    })();
    if let Err(e) = seq {
        report.fail(format!(
            "{} step 4 change clock format failed: {e}",
            env.tag
        ));
        return;
    }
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
    let _ = cfg.backend.screenshot(
        &cfg.out_dir
            .join(format!("{}-step4-settings-changed.png", env.tag)),
    );
    close_settings_after_change(cfg, env, win, pid, report);
}

fn close_settings_after_change(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    if let Err(e) = close_settings_modal(cfg, env, win, pid, "step4-settings-closed") {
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
    let _ = cfg
        .backend
        .click(win, pid, pts.composer_center.0, pts.composer_center.1);
    let _ = cfg.backend.send_key(win, pid, Key::CtrlA);
    let _ = cfg.backend.type_text(win, pid, PERSIST_CLIP_TEXT);
    let _ = cfg.backend.send_key(win, pid, Key::CtrlA);
    let _ = cfg.backend.send_key(win, pid, Key::CtrlC);
    let _ = cfg.backend.send_key(win, pid, Key::BackSpace);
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
        Err(e) => report.note(format!(
            "- {} clipboard prime before close note: {e}",
            env.tag
        )),
    }
}

fn type_draft_text(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    expected: &str,
) -> Result<(), String> {
    let drafts_path = env.state_home.join("drafts.json");
    let mut last_err = String::new();
    for _ in 0..3 {
        cfg.backend.send_key(win, pid, Key::CtrlA)?;
        cfg.backend.send_key(win, pid, Key::BackSpace)?;
        cfg.backend.type_text(win, pid, expected)?;
        match wait_until("draft text saved", Duration::from_secs(4), || {
            let raw = read_text_file(&drafts_path)?;
            check_draft_text_json(&raw, expected)
        }) {
            Ok(()) => return Ok(()),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}
