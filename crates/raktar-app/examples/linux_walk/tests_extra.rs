//! Regression tests for every R1 repaired check with wrong pictures and wrong states.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use raktar_app::theme::{SIDEBAR_WIDTH, TOP_BAR_HEIGHT};
use serde_json::json;

use crate::backend_proc::{
    find_sway_node, parse_proc_sid, parse_proc_state_alive, parse_proc_status_state_and_threads,
    parse_x11_active_window_id, parse_x11_pid, parse_xwininfo, read_proc_close_diagnostics_in,
    x11_active_window_matches, x11_has_real_name,
};
use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR};
use crate::emit_lines;
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::picture_checks::{
    LIGHT_ACCENT, LIGHT_DANGER, LIGHT_FOCUS_MARK, LIGHT_HOVER_BACKGROUND, check_control_hovered,
    check_home_scaled, check_no_copy_error_banner, check_no_welcome_gate, check_picture_changed,
    check_restarted_thread_visible, check_scaled_sharpness,
    check_settings_closed_to_welcome_or_workspace, check_settings_closed_to_workspace,
    check_timeline_changed, check_workspace_changed, check_workspace_painted,
    find_timeline_link_point, theme_control_points,
};
use crate::store_probe::parse_rkm_row;
use crate::tests::{DARK_INK, RECT_1X, paint_rect, painted_workspace_image, solid_image};
use crate::walk_lifecycle::{
    capture_log_baseline, check_logs_clean_in, collect_app_stdio_logs, has_new_server_ready,
    server_logs_have_new_marker,
};
use crate::window_checks::LIGHT_PANEL;

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn fresh_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "raktar-linux-walk-test-{label}-{}-{seq}",
        std::process::id()
    ));
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("clear stale temp test dir");
    }
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn blank_white_with_border() -> RgbImage {
    let mut img = solid_image(1100, 780, LIGHT_BACKGROUND);
    paint_rect(&mut img, 0, 0, 1100, 2, LIGHT_BORDER);
    paint_rect(&mut img, 0, 778, 1100, 2, LIGHT_BORDER);
    paint_rect(&mut img, 0, 0, 2, 780, LIGHT_BORDER);
    paint_rect(&mut img, 1098, 0, 2, 780, LIGHT_BORDER);
    img
}

#[test]
fn negative_checks_reject_black_white_and_bordered_blank() {
    let good = painted_workspace_image();
    let black = solid_image(1100, 780, Rgb { r: 0, g: 0, b: 0 });
    let white = solid_image(1100, 780, LIGHT_PANEL);
    let bordered = blank_white_with_border();

    for bad in [&black, &white, &bordered] {
        assert!(check_workspace_painted(bad, RECT_1X).is_err());
        assert!(check_no_welcome_gate(bad, RECT_1X).is_err());
        assert!(check_settings_closed_to_workspace(bad, RECT_1X).is_err());
        assert!(check_settings_closed_to_welcome_or_workspace(bad, RECT_1X).is_err());
        assert!(check_no_copy_error_banner(bad, RECT_1X).is_err());
        assert!(check_picture_changed(&good, bad, RECT_1X, 1.0).is_err());
        assert!(check_workspace_changed(&good, bad, RECT_1X, 1.0).is_err());
    }

    assert!(check_workspace_painted(&good, RECT_1X).is_ok());
    assert!(check_no_welcome_gate(&good, RECT_1X).is_ok());
    assert!(check_settings_closed_to_workspace(&good, RECT_1X).is_ok());
    assert!(check_settings_closed_to_welcome_or_workspace(&good, RECT_1X).is_ok());
    assert!(check_no_copy_error_banner(&good, RECT_1X).is_ok());
    let mut banner = good;
    paint_rect(&mut banner, 300, 80, 200, 4, LIGHT_DANGER);
    assert!(check_no_copy_error_banner(&banner, RECT_1X).is_err());
}

#[test]
fn restarted_thread_visible_requires_sidebar_and_link() {
    let bordered = blank_white_with_border();
    assert!(check_restarted_thread_visible(&bordered, RECT_1X).is_err());

    let no_link = painted_workspace_image();
    assert!(check_restarted_thread_visible(&no_link, RECT_1X).is_err());

    let mut with_link = no_link;
    let x = SIDEBAR_WIDTH as u32 + 80;
    let y = TOP_BAR_HEIGHT as u32 + 200;
    paint_rect(&mut with_link, x, y, 80, 12, LIGHT_ACCENT);
    assert!(check_restarted_thread_visible(&with_link, RECT_1X).is_ok());
}

#[test]
fn link_finder_rejects_focus_mark_color_and_accepts_accent() {
    let mut focus_only = painted_workspace_image();
    let x = SIDEBAR_WIDTH as u32 + 100;
    let y = TOP_BAR_HEIGHT as u32 + 240;
    paint_rect(&mut focus_only, x, y, 120, 14, LIGHT_FOCUS_MARK);
    assert!(find_timeline_link_point(&focus_only, RECT_1X).is_err());

    let mut accent = painted_workspace_image();
    paint_rect(&mut accent, x, y, 80, 12, LIGHT_ACCENT);
    assert!(find_timeline_link_point(&accent, RECT_1X).is_ok());
}

#[test]
fn control_hover_check_requires_hover_background() {
    let pts = theme_control_points(RECT_1X);
    let plain = painted_workspace_image();
    assert!(check_control_hovered(&plain, RECT_1X, pts.sidebar_settings).is_err());

    let mut hovered = plain;
    let hx = pts.sidebar_settings.0.saturating_sub(20);
    let hy = pts.sidebar_settings.1.saturating_sub(8);
    paint_rect(&mut hovered, hx, hy, 40, 16, LIGHT_HOVER_BACKGROUND);
    assert!(check_control_hovered(&hovered, RECT_1X, pts.sidebar_settings).is_ok());
}

#[test]
fn server_ready_ignores_old_log_file_and_accepts_new_bytes_or_file() {
    let root = fresh_temp_dir("ready");
    let logs = root.join("logs");
    fs::create_dir_all(&logs).expect("mkdir logs");
    let old_log = logs.join("server-log-1.log");
    fs::write(&old_log, "{\"event\":\"server_ready\"}\n").expect("write old log");

    let base1 = capture_log_baseline(&root);
    assert!(!has_new_server_ready(&logs, &base1).expect("scan 1"));

    fs::write(
        &old_log,
        "{\"event\":\"server_ready\"}\n{\"event\":\"tick\"}\n",
    )
    .expect("append");
    assert!(!has_new_server_ready(&logs, &base1).expect("scan 2"));

    fs::write(
        &old_log,
        "{\"event\":\"server_ready\"}\n{\"event\":\"tick\"}\n{\"event\":\"server_ready\"}\n",
    )
    .expect("append ready");
    assert!(has_new_server_ready(&logs, &base1).expect("scan 3"));

    let base2 = capture_log_baseline(&root);
    assert!(!has_new_server_ready(&logs, &base2).expect("scan 4"));
    fs::write(
        logs.join("server-log-2.log"),
        "{\"message\":\"server is ready\"}\n",
    )
    .expect("new file");
    assert!(has_new_server_ready(&logs, &base2).expect("scan 5"));
    fs::remove_dir_all(&root).expect("remove temp dir");
}

#[test]
fn logs_clean_fails_on_missing_or_empty_dir_and_bad_stdio_log() {
    let root = fresh_temp_dir("logs-clean");
    let logs = root.join("logs");
    assert!(check_logs_clean_in(&logs, &[]).is_err());

    fs::create_dir_all(&logs).expect("mkdir logs");
    assert!(check_logs_clean_in(&logs, &[]).is_err());

    fs::write(
        logs.join("server-log-1.log"),
        "{\"event\":\"server_ready\"}\n",
    )
    .expect("server");
    let clean_err = root.join("app-stderr.log");
    fs::write(&clean_err, "MESA: warning\n").expect("clean err");
    assert!(check_logs_clean_in(&logs, std::slice::from_ref(&clean_err)).is_ok());

    let panic_err = root.join("app-panic-stderr.log");
    fs::write(&panic_err, "thread 'main' panicked at src/main.rs:10:5\n").expect("panic err");
    assert!(check_logs_clean_in(&logs, &[panic_err]).is_err());

    fs::write(logs.join("server-log-2.log"), "event=error_window\n").expect("error window");
    assert!(check_logs_clean_in(&logs, &[clean_err]).is_err());
    fs::remove_dir_all(&root).expect("remove temp dir");
}

#[test]
fn proc_state_treats_zombie_and_dead_as_not_alive() {
    assert!(!parse_proc_state_alive("123 (raktar) Z 100 100 100 0"));
    assert!(!parse_proc_state_alive("123 (raktar) X 100 100 100 0"));
    assert!(!parse_proc_state_alive("123 (raktar) x 100 100 100 0"));
    assert!(!parse_proc_state_alive("malformed"));
    assert!(parse_proc_state_alive("123 (raktar) S 100 100 100 0"));
    assert!(parse_proc_state_alive("123 (my ) app) R 100 100 100 0"));
}

#[test]
fn x11_pid_and_active_window_parsers_require_exact_match() {
    assert_eq!(parse_x11_pid("_NET_WM_PID(CARDINAL) = 1234\n"), Some(1234));
    assert_ne!(parse_x11_pid("_NET_WM_PID(CARDINAL) = 1234\n"), Some(123));
    assert_eq!(parse_x11_pid("_NET_WM_PID(CARDINAL) = 123\n"), Some(123));
    assert_eq!(parse_x11_pid("_NET_WM_PID: not found."), None);

    let active_long = "_NET_ACTIVE_WINDOW(WINDOW): window id # 0x4000010\n";
    let active_exact = "_NET_ACTIVE_WINDOW(WINDOW): window id # 0x400001\n";
    let active_padded = "_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0400001, 0x0\n";
    assert!(!x11_active_window_matches(active_long, "0x400001"));
    assert!(x11_active_window_matches(active_exact, "0x400001"));
    assert!(x11_active_window_matches(active_padded, "0x400001"));
}

#[test]
fn backend_xwininfo_sway_and_sid_parsers() {
    let xwi = "Absolute upper-left X:  12\nAbsolute upper-left Y:  34\nWidth: 1100\nHeight: 780\n";
    assert_eq!(
        parse_xwininfo(xwi).expect("xwininfo"),
        WindowRect {
            x: 12,
            y: 34,
            width: 1100,
            height: 780
        }
    );
    assert!(parse_xwininfo("Width: 1100\n").is_err());

    let tree = json!({
        "nodes": [{
            "id": 9,
            "pid": 4242,
            "app_id": "raktar-code",
            "type": "floating_con",
            "focused": true,
            "urgent": false,
            "visible": true,
            "rect": { "x": 80, "y": 10, "width": 1100, "height": 780 }
        }]
    });
    let node = find_sway_node(&tree, 4242, "raktar-code").expect("sway node");
    assert_eq!(node.id, "9");
    assert!(node.focused && !node.minimized);
    assert!(find_sway_node(&tree, 9999, "raktar-code").is_none());

    assert_eq!(
        parse_proc_sid("123 (raktar-server) S 100 100 100 0"),
        Some(100)
    );
    assert_eq!(parse_proc_sid("malformed"), None);
}

#[test]
fn settings_closed_accepts_ready_welcome_gate_and_rejects_blank() {
    let mut ready_welcome = solid_image(1100, 780, LIGHT_BACKGROUND);
    paint_rect(&mut ready_welcome, 240, 120, 220, 24, DARK_INK);
    paint_rect(&mut ready_welcome, 240, 260, 560, 1, LIGHT_FOCUS_MARK);
    paint_rect(&mut ready_welcome, 240, 296, 560, 1, LIGHT_FOCUS_MARK);
    assert!(check_settings_closed_to_welcome_or_workspace(&ready_welcome, RECT_1X).is_ok());

    let bordered = blank_white_with_border();
    assert!(check_settings_closed_to_welcome_or_workspace(&bordered, RECT_1X).is_err());
}

#[test]
fn emit_lines_fails_when_target_path_is_a_directory() {
    let dir = fresh_temp_dir("emit-err");
    let res = emit_lines(&["failure line".to_string()], Some(&dir));
    assert!(res.is_err());
    fs::remove_dir_all(&dir).expect("remove temp dir");
}

#[test]
fn scaled_sharpness_rejects_black_with_one_light_pixel_and_white_with_dark_border() {
    let rect_150 = WindowRect {
        x: 0,
        y: 0,
        width: 1650,
        height: 1170,
    };
    let mut black_one_light = solid_image(1650, 1170, Rgb { r: 0, g: 0, b: 0 });
    paint_rect(&mut black_one_light, 200, 200, 2, 2, LIGHT_BACKGROUND);
    assert!(
        !check_scaled_sharpness(&black_one_light, rect_150, 150)
            .expect("black check")
            .ok
    );

    let mut white_dark_border = solid_image(1650, 1170, LIGHT_BACKGROUND);
    paint_rect(&mut white_dark_border, 0, 0, 1650, 4, DARK_INK);
    paint_rect(&mut white_dark_border, 0, 1166, 1650, 4, DARK_INK);
    paint_rect(&mut white_dark_border, 0, 0, 4, 1170, DARK_INK);
    paint_rect(&mut white_dark_border, 1646, 0, 4, 1170, DARK_INK);
    assert!(
        !check_scaled_sharpness(&white_dark_border, rect_150, 150)
            .expect("border check")
            .ok
    );
}

#[test]
fn home_scaled_rejects_sidebar_only_and_black_main_area() {
    let rect_150 = WindowRect {
        x: 0,
        y: 0,
        width: 1650,
        height: 1170,
    };
    let welcome = solid_image(1650, 1170, LIGHT_BACKGROUND);
    let only_sidebar = solid_image(1650, 1170, LIGHT_SIDEBAR);
    assert!(check_home_scaled(&welcome, &only_sidebar, rect_150, 150).is_err());

    let mut black_main = solid_image(1650, 1170, Rgb { r: 0, g: 0, b: 0 });
    paint_rect(&mut black_main, 0, 54, 384, 1116, LIGHT_SIDEBAR);
    paint_rect(&mut black_main, 40, 100, 120, 24, DARK_INK);
    assert!(check_home_scaled(&welcome, &black_main, rect_150, 150).is_err());
}

#[test]
fn copy_error_banner_catches_danger_pixels_right_below_top_bar() {
    let mut img = painted_workspace_image();
    let y = TOP_BAR_HEIGHT as u32 + 4;
    paint_rect(&mut img, SIDEBAR_WIDTH as u32 + 40, y, 80, 4, LIGHT_DANGER);
    assert!(check_no_copy_error_banner(&img, RECT_1X).is_err());
}

#[test]
fn timeline_changed_ignores_composer_focus_ring_and_detects_timeline_change() {
    let before = painted_workspace_image();
    let mut focus_only = before.clone();
    paint_rect(&mut focus_only, 300, 720, 600, 40, LIGHT_FOCUS_MARK);
    assert!(check_timeline_changed(&before, &focus_only, RECT_1X, 0.05).is_err());

    let mut timeline_edit = before.clone();
    paint_rect(&mut timeline_edit, 320, 200, 300, 40, DARK_INK);
    assert!(check_timeline_changed(&before, &timeline_edit, RECT_1X, 0.05).is_ok());
}

#[test]
fn rkm_row_error_names_row_and_collect_logs_errors_on_missing_dir() {
    let err = parse_rkm_row("thread", "t-9", "not-rkm1").expect_err("broken rkm1");
    assert!(err.contains("thread/t-9"), "missing row name in: {err}");

    let missing = fresh_temp_dir("missing-logs").join("does-not-exist");
    assert!(collect_app_stdio_logs(&missing, "x11-").is_err());
    fs::remove_dir_all(missing.parent().expect("parent")).expect("clean");
}

#[test]
fn new_marker_and_exact_walk_log_scan_ignore_old_or_unrelated_logs() {
    let root = fresh_temp_dir("marker-and-exact");
    let logs = root.join("logs");
    fs::create_dir_all(&logs).expect("mkdir logs");
    let srv = logs.join("server-log-1.log");
    fs::write(&srv, "event=url_open_failed\n").expect("old marker");
    let base = capture_log_baseline(&root);
    assert!(server_logs_have_new_marker(&root, &base, "event=url_open_failed").is_err());

    fs::write(&srv, "event=url_open_failed\nevent=url_open_failed\n").expect("new marker");
    assert!(server_logs_have_new_marker(&root, &base, "event=url_open_failed").is_ok());

    let walk_out = root.join("x11-walk1-stdout.log");
    let unrelated = root.join("x11-scale-125-stderr.log");
    fs::write(&walk_out, "ok\n").expect("walk out");
    fs::write(&unrelated, "panicked at other\n").expect("unrelated");
    assert!(check_logs_clean_in(&logs, std::slice::from_ref(&walk_out)).is_ok());
    assert!(check_logs_clean_in(&logs, &[root.join("missing.log")]).is_err());
    fs::remove_dir_all(&root).expect("clean");
}

#[test]
fn x11_has_real_name_requires_real_property_value() {
    assert!(!x11_has_real_name(
        "_NET_WM_NAME:  not found.\n",
        "WM_NAME:  not found.\n"
    ));
    assert!(!x11_has_real_name(
        "_NET_WM_NAME(UTF8_STRING) = \"\"\n",
        "WM_NAME(STRING) = \"\"\n"
    ));
    assert!(x11_has_real_name(
        "_NET_WM_NAME(UTF8_STRING) = \"Raktar Code\"\n",
        ""
    ));
    assert!(x11_has_real_name(
        "_NET_WM_NAME(UTF8_STRING) = \"project / answer\"\n",
        ""
    ));
}

#[test]
fn close_timeout_diagnostics_read_active_window_status_and_wchan_without_environ() {
    assert_eq!(
        parse_x11_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x400001\n"),
        "0x400001"
    );
    assert_eq!(
        parse_x11_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0\n"),
        "0x0"
    );
    assert_eq!(parse_x11_active_window_id(""), "none");

    let sample_status = "Name:\traktar\nState:\tS (sleeping)\nPid:\t42\nThreads:\t3\nUid:\t1000\n";
    let (state, threads) = parse_proc_status_state_and_threads(sample_status);
    assert_eq!(state.as_deref(), Some("S (sleeping)"));
    assert_eq!(threads.as_deref(), Some("3"));

    let root = fresh_temp_dir("proc-diag");
    let pid_dir = root.join("42");
    let task_a = pid_dir.join("task").join("42");
    let task_b = pid_dir.join("task").join("105");
    fs::create_dir_all(&task_a).expect("task a");
    fs::create_dir_all(&task_b).expect("task b");
    fs::write(pid_dir.join("status"), sample_status).expect("status");
    fs::write(pid_dir.join("environ"), "SENSITIVE_MARKER=never_read\0").expect("decoy environ");
    fs::write(task_a.join("wchan"), "do_epoll_wait\n").expect("wchan a");
    fs::write(task_b.join("wchan"), "futex_wait_queue\n").expect("wchan b");

    let diag = read_proc_close_diagnostics_in(&root, 42);
    assert!(diag.contains("State=S (sleeping)"), "missing state: {diag}");
    assert!(diag.contains("Threads=3"), "missing threads: {diag}");
    assert!(
        diag.contains("wchan=[42=do_epoll_wait,105=futex_wait_queue]"),
        "missing wchan: {diag}"
    );
    assert!(
        !diag.contains("SENSITIVE_MARKER"),
        "must never read environ: {diag}"
    );
    fs::remove_dir_all(&root).expect("clean");
}
