//! Open points 7 (link opener) and 8 (clipboard) for linux_walk.

use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::backend::{Key, WindowInfo};
use crate::load_png;
use crate::picture_checks::{
    check_no_copy_error_banner, find_timeline_link_point, theme_control_points,
};
use crate::store_probe::{check_clipboard_contains, check_url_opener_capture, read_text_file};
use crate::walk_lifecycle::{
    launch_and_wait, server_logs_have_marker, step5_close_and_verify, wait_until,
};
use crate::walk_steps::{WalkConfig, WalkEnv, WalkReport};
use crate::window_checks::check_notice_present;

const CLIP_WAIT: Duration = Duration::from_secs(10);
const LINK_WAIT: Duration = Duration::from_secs(10);
const EXTERNAL_PASTE_TEXT: &str = "external-clipboard-check-704";
const ANSWER_COPY_SNIPPET: &str = "This answer shows **bold**";
const EXPECTED_WEB_LINK: &str = "https://example.com";
const URL_OPEN_FAILED_MARKER: &str = "event=url_open_failed";

/// Create a tiny xdg-open stand-in script that records each argument to `capture_file`.
pub fn create_fake_xdg_open(bin_dir: &Path, capture_file: &Path) -> Result<(), String> {
    let script_path = bin_dir.join("xdg-open");
    let content = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"{}\"\n",
        capture_file.display()
    );
    fs::write(&script_path, content).map_err(|e| format!("write fake xdg-open: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&script_path, perms)
            .map_err(|e| format!("chmod fake xdg-open: {e}"))?;
    }
    Ok(())
}

/// Open point 8: copy timeline text -> external clipboard + composer, and external -> composer.
pub fn run_clipboard_checks(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    // From composer right after `answer` finishes: Shift+Tab x1 lands on Message Copy button.
    let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
    let _ = cfg.backend.send_key(win, pid, Key::Return);
    match wait_until(
        "timeline copy reaches external clipboard",
        CLIP_WAIT,
        || {
            let got = cfg.backend.read_clipboard()?;
            check_clipboard_contains(&got, ANSWER_COPY_SNIPPET)?;
            Ok(got)
        },
    ) {
        Ok(got) => {
            let png = cfg.out_dir.join(format!("{}-point8-copied.png", env.tag));
            let banner_ok = cfg
                .backend
                .screenshot(&png)
                .and_then(|()| load_png(&png))
                .and_then(|img| check_no_copy_error_banner(&img, win.rect));
            match banner_ok {
                Ok(()) => report.note(format!(
                    "- {} point 8a passed: copied timeline message ({} bytes) read by external clipboard tool with no error banner.",
                    env.tag,
                    got.len()
                )),
                Err(err) => report.fail(format!("{} point 8a copy banner check failed: {err}", env.tag)),
            }
        }
        Err(e) => report.fail(format!("{} point 8a timeline copy failed: {e}", env.tag)),
    }

    // Tab back to composer, paste timeline copy and verify thread-texts.json holds it.
    let _ = cfg.backend.send_key(win, pid, Key::Tab);
    let _ = cfg.backend.send_key(win, pid, Key::CtrlV);
    let texts_path = env.state_home.join("thread-texts.json");
    match wait_until(
        "timeline paste saved in thread-texts.json",
        CLIP_WAIT,
        || {
            let raw = read_text_file(&texts_path)?;
            check_clipboard_contains(&raw, ANSWER_COPY_SNIPPET)
        },
    ) {
        Ok(()) => {
            let png = cfg
                .out_dir
                .join(format!("{}-point8-pasted-timeline.png", env.tag));
            let _ = cfg.backend.screenshot(&png);
            report.note(format!(
                "- {} point 8b passed: pasted timeline text into composer (picture + thread-texts.json).",
                env.tag
            ));
        }
        Err(e) => report.fail(format!(
            "{} point 8b paste into composer failed: {e}",
            env.tag
        )),
    }

    // Clear composer, write external text into system clipboard, paste into composer.
    let _ = cfg.backend.send_key(win, pid, Key::CtrlA);
    let _ = cfg.backend.send_key(win, pid, Key::BackSpace);
    if let Err(e) = cfg.backend.write_clipboard(EXTERNAL_PASTE_TEXT) {
        report.fail(format!(
            "{} point 8c external write_clipboard failed: {e}",
            env.tag
        ));
        return;
    }
    let _ = cfg.backend.send_key(win, pid, Key::CtrlV);
    match wait_until(
        "external paste saved in thread-texts.json",
        CLIP_WAIT,
        || {
            let raw = read_text_file(&texts_path)?;
            check_clipboard_contains(&raw, EXTERNAL_PASTE_TEXT)
        },
    ) {
        Ok(()) => {
            let png = cfg
                .out_dir
                .join(format!("{}-point8-pasted-external.png", env.tag));
            let _ = cfg.backend.screenshot(&png);
            report.note(format!(
                "- {} point 8c passed: pasted text from external tool into composer (picture + thread-texts.json).",
                env.tag
            ));
        }
        Err(e) => report.fail(format!(
            "{} point 8c paste from external tool failed: {e}",
            env.tag
        )),
    }
    let _ = cfg.backend.send_key(win, pid, Key::CtrlA);
    let _ = cfg.backend.send_key(win, pid, Key::BackSpace);
}

/// Open point 8d: check whether clipboard contents survive after the app exits.
pub fn verify_clipboard_after_exit(
    cfg: &WalkConfig,
    env: &WalkEnv,
    expected: &str,
    report: &mut WalkReport,
) {
    match cfg.backend.read_clipboard() {
        Ok(text) if text == expected => {
            report.note(format!(
                "- {} point 8d: copied text stayed in clipboard after app exit.",
                env.tag
            ));
        }
        Ok(other) => {
            report.note(format!(
                "- {} point 8d: clipboard after app exit held {} bytes (cleared/changed; no clipboard manager daemon running).",
                env.tag,
                other.len()
            ));
        }
        Err(err) => {
            report.note(format!(
                "- {} point 8d: clipboard empty after app exit ({err}); expected without a desktop clipboard manager.",
                env.tag
            ));
        }
    }
}

/// Open point 7a: activate allowed web link and confirm only allowed web scheme reaches xdg-open.
pub fn run_link_opener_check(
    cfg: &WalkConfig,
    env: &WalkEnv,
    win: &WindowInfo,
    pid: u32,
    report: &mut WalkReport,
) {
    let answer_png = cfg.out_dir.join(format!("{}-step2-answer.png", env.tag));
    let _ = cfg.backend.screenshot(&answer_png);
    let clicked = load_png(&answer_png)
        .and_then(|img| find_timeline_link_point(&img, win.rect))
        .and_then(|(lx, ly)| cfg.backend.click(win, pid, lx, ly));
    if clicked.is_err() {
        // Fallback to keyboard navigation: from composer Shift+Tab x3 reaches the web link.
        let pts = theme_control_points(win.rect);
        let _ = cfg
            .backend
            .click(win, pid, pts.composer_center.0, pts.composer_center.1);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::ShiftTab);
        let _ = cfg.backend.send_key(win, pid, Key::Return);
    }
    match wait_until("fake xdg-open capture", LINK_WAIT, || {
        let raw = read_text_file(&env.url_capture)?;
        check_url_opener_capture(&raw, EXPECTED_WEB_LINK)
    }) {
        Ok(()) => {
            let png = cfg
                .out_dir
                .join(format!("{}-point7a-link-opened.png", env.tag));
            let _ = cfg.backend.screenshot(&png);
            report.note(format!(
                "- {} point 7a passed: fake xdg-open captured '{EXPECTED_WEB_LINK}' with no disallowed scheme.",
                env.tag
            ));
        }
        Err(e) => report.fail(format!("{} point 7a link opener failed: {e}", env.tag)),
    }
}

/// Open point 7b: run with no xdg-open on PATH and prove error notice + app log event show.
pub fn run_missing_opener_check(cfg: &WalkConfig, env: &WalkEnv, report: &mut WalkReport) {
    let Ok((mut child, win)) =
        launch_and_wait(cfg, env, "no-opener", Some(&env.empty_path), report)
    else {
        return;
    };
    let pid = child.id();
    let pts = theme_control_points(win.rect);
    let _ = cfg.backend.click(
        &win,
        pid,
        pts.sidebar_first_thread.0,
        pts.sidebar_first_thread.1,
    );
    let _ = cfg
        .backend
        .click(&win, pid, pts.composer_center.0, pts.composer_center.1);
    let _ = cfg.backend.send_key(&win, pid, Key::Home);
    let before_png = cfg.out_dir.join(format!("{}-point7b-before.png", env.tag));
    let link_pt = wait_until("web link visible after Home", LINK_WAIT, || {
        cfg.backend.screenshot(&before_png)?;
        let img = load_png(&before_png)?;
        find_timeline_link_point(&img, win.rect)
    });
    match link_pt {
        Ok((lx, ly)) => {
            let _ = cfg.backend.click(&win, pid, lx, ly);
            let after_png = cfg
                .out_dir
                .join(format!("{}-point7b-missing-opener.png", env.tag));
            let notice_ok = wait_until("missing opener notice", LINK_WAIT, || {
                cfg.backend.screenshot(&after_png)?;
                let before = load_png(&before_png)?;
                let after = load_png(&after_png)?;
                let rep =
                    check_notice_present(&before, &after, win.rect).map_err(|e| e.to_string())?;
                if rep.ok {
                    Ok(rep.format_line())
                } else {
                    Err(rep.format_line())
                }
            });
            let log_ok = wait_until("url_open_failed log event", LINK_WAIT, || {
                server_logs_have_marker(&env.state_home, URL_OPEN_FAILED_MARKER)
            });
            match (notice_ok, log_ok) {
                (Ok(n), Ok(l)) => report.note(format!(
                    "- {} point 7b passed: missing xdg-open showed error notice ({n}) and logged ({l}).",
                    env.tag
                )),
                (n, l) => report.fail(format!(
                    "{} point 7b missing opener failed: notice={n:?} log={l:?}",
                    env.tag
                )),
            }
        }
        Err(e) => report.fail(format!("{} point 7b could not find web link: {e}", env.tag)),
    }
    step5_close_and_verify(cfg, env, &win, &mut child, pid, "no-opener", report);
}
