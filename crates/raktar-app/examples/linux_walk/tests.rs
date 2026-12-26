//! Unit tests for store, rkm1, scale and second-start checks of linux_walk.

use raktar_app::preferences::ClockFormat;
use raktar_app::theme::{SIDEBAR_WIDTH, TOP_BAR_HEIGHT};

use crate::backend::{BackendKind, WindowInfo};
use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::picture_checks::{
    LIGHT_ACCENT, check_home_scaled, check_picture_changed, check_scaled_sharpness,
    check_settings_open, find_non_black_window_rect, find_timeline_link_point,
    find_welcome_button_scaled, theme_control_points,
};
use crate::rkm_parse::parse_rkm_record;
use crate::store_probe::{
    AgentSettingsFact, ApprovalFact, MessageFact, ProjectFact, ProviderRecordFact, RunFact,
    StoreSnapshot, ThreadFact, check_agent_ready, check_answer_completed, check_approval_resolved,
    check_clipboard_contains, check_device_preferences_json, check_draft_text_json,
    check_pending_approval, check_permission_mode, check_project_added, check_run_stopped,
    check_run_waiting, check_url_opener_capture,
};
use crate::walk_lifecycle::{SecondStartVerdict, evaluate_second_start};
use crate::walk_scale::{capture_rect_for_scale, click_point_for_scale, expected_window_size};
use crate::walk_second_start::{
    LaunchProbe, TokenProbeScriptConfig, build_desktop_entry, build_token_probe_script,
    check_activation_log_lines, check_cleared_clipboard_result, check_thread_texts_cleared,
    parse_launch_probe,
};
use crate::walk_token_leak::{
    bytes_contain_subslice, collect_all_scan_files, load_captured_tokens, scan_files_for_tokens,
};
use crate::window_checks::LIGHT_PANEL;

pub(crate) const DARK_INK: Rgb = Rgb {
    r: 30,
    g: 30,
    b: 30,
};
pub(crate) const RECT_1X: WindowRect = WindowRect {
    x: 0,
    y: 0,
    width: 1100,
    height: 780,
};

pub(crate) fn solid_image(width: u32, height: u32, color: Rgb) -> RgbImage {
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for _ in 0..(width * height) {
        rgb.push(color.r);
        rgb.push(color.g);
        rgb.push(color.b);
    }
    RgbImage::from_rgb(width, height, rgb).expect("solid image")
}

pub(crate) fn paint_rect(img: &mut RgbImage, x0: u32, y0: u32, w: u32, h: u32, color: Rgb) {
    let img_w = img.width();
    let img_h = img.height();
    let mut bytes = img.as_bytes().to_vec();
    for y in y0..(y0 + h).min(img_h) {
        for x in x0..(x0 + w).min(img_w) {
            let idx = ((y * img_w + x) * 3) as usize;
            bytes[idx] = color.r;
            bytes[idx + 1] = color.g;
            bytes[idx + 2] = color.b;
        }
    }
    *img = RgbImage::from_rgb(img_w, img_h, bytes).expect("updated image");
}

pub(crate) fn painted_workspace_image() -> RgbImage {
    let mut img = solid_image(1100, 780, LIGHT_BACKGROUND);
    let sw = SIDEBAR_WIDTH as u32;
    let th = TOP_BAR_HEIGHT as u32;
    paint_rect(&mut img, 0, th, sw, 780 - th, LIGHT_SIDEBAR);
    paint_rect(&mut img, sw, th, 1, 780 - th, LIGHT_BORDER);
    paint_rect(&mut img, 20, th + 20, 120, 24, DARK_INK);
    paint_rect(&mut img, sw + 40, th + 40, 200, 24, DARK_INK);
    img
}

fn draw_button_box(img: &mut RgbImage, cx: u32, top: u32, height: u32, half_w: u32) {
    let x0 = cx.saturating_sub(half_w);
    paint_rect(img, x0, top, half_w * 2, 1, LIGHT_BORDER);
    paint_rect(img, x0, top + height, half_w * 2, 1, LIGHT_BORDER);
}

fn good_snapshot() -> StoreSnapshot {
    let runs = ["completed", "completed", "running", "interrupted"]
        .into_iter()
        .map(|s| RunFact { status: s.into() })
        .collect();
    let messages = [
        "This answer shows **bold** and https://example.com",
        "You said yes.",
        "Waiting for the stop.",
    ]
    .into_iter()
    .map(|t| MessageFact {
        role: "assistant".into(),
        text: t.into(),
    })
    .collect();
    StoreSnapshot {
        projects: vec![ProjectFact {
            workspace_root: "/tmp/project".into(),
        }],
        threads: vec![ThreadFact {
            permission_mode: "ask_first".into(),
        }],
        runs,
        approvals: vec![
            ApprovalFact {
                state: "resolved".into(),
                decision: Some("approve".into()),
            },
            ApprovalFact {
                state: "pending".into(),
                decision: None,
            },
        ],
        messages,
        agent_settings: vec![AgentSettingsFact {
            enabled: true,
            executable: "/bin/fake".into(),
            arguments: vec!["--by-hand=/tmp".into()],
        }],
        provider_records: vec![ProviderRecordFact {
            status: "ready".into(),
        }],
    }
}

#[test]
fn rkm_parser_decodes_valid_record_and_rejects_broken_input() {
    let raw = r#"rkm1 1 {"run_id":"r1","ordinal":u4,"offset":i-2,"ok":true,"items":["a\n\u{4e2d}"],"opt":("some":"approve")}"#;
    let val = parse_rkm_record(raw).expect("valid rkm1");
    assert_eq!(val["run_id"], "r1");
    assert_eq!(val["ordinal"], 4);
    assert_eq!(val["offset"], -2);
    assert_eq!(val["ok"], true);
    assert_eq!(val["items"][0], "a\n中");
    assert_eq!(val["opt"]["tag"], "some");
    assert_eq!(val["opt"]["value"], "approve");

    assert!(parse_rkm_record("json {\"a\":1}").is_err());
    assert!(parse_rkm_record("rkm1 1 {\"a\":u}").is_err());
    assert!(parse_rkm_record("rkm1 1 {\"a\":1} trailing").is_err());
}

#[test]
fn store_checks_reject_empty_snapshot() {
    let empty = StoreSnapshot::default();
    assert!(check_agent_ready(&empty, "/bin/fake", "--by-hand=/tmp").is_err());
    assert!(check_project_added(&empty, "/tmp/project").is_err());
    assert!(check_answer_completed(&empty).is_err());
    assert!(check_permission_mode(&empty, "ask_first").is_err());
    assert!(check_pending_approval(&empty, 1).is_err());
    assert!(check_approval_resolved(&empty, "approve", "You said yes.", 2).is_err());
    assert!(check_run_waiting(&empty, 4).is_err());
    assert!(check_run_stopped(&empty, 4).is_err());
}

#[test]
fn store_checks_accept_good_state_and_reject_wrong_values() {
    let good = good_snapshot();
    assert!(check_agent_ready(&good, "/bin/fake", "--by-hand=/tmp").is_ok());
    assert!(check_agent_ready(&good, "/bin/other", "--by-hand=/tmp").is_err());
    assert!(check_project_added(&good, "/tmp/project").is_ok());
    assert!(check_project_added(&good, "/tmp/wrong").is_err());
    assert!(check_answer_completed(&good).is_ok());
    assert!(check_permission_mode(&good, "ask_first").is_ok());
    assert!(check_permission_mode(&good, "unrestricted").is_err());
    assert!(check_pending_approval(&good, 2).is_ok());
    assert!(check_pending_approval(&good, 3).is_err());
    assert!(check_approval_resolved(&good, "approve", "You said yes.", 2).is_ok());
    assert!(check_approval_resolved(&good, "decline", "You said no.", 2).is_err());
    assert!(check_run_waiting(&good, 4).is_ok());
    assert!(check_run_stopped(&good, 4).is_ok());
}

#[test]
fn preferences_url_and_clipboard_checks_reject_wrong_values() {
    let prefs_24 = r#"{"appearance_mode":"system","interface_language":"en","clock_format":"24_hour","send_shortcut":"enter"}"#;
    assert!(check_device_preferences_json(prefs_24, ClockFormat::TwentyFourHour).is_ok());
    assert!(check_device_preferences_json(prefs_24, ClockFormat::TwelveHour).is_err());
    assert!(check_device_preferences_json("not-json", ClockFormat::TwentyFourHour).is_err());

    assert!(check_url_opener_capture("https://example.com\n", "https://example.com").is_ok());
    assert!(check_url_opener_capture("", "https://example.com").is_err());
    assert!(
        check_url_opener_capture(
            "https://example.com\nfile:///tmp/secret.txt\n",
            "https://example.com"
        )
        .is_err()
    );
    assert!(check_url_opener_capture("mailto:a@example.com\n", "https://example.com").is_err());
    assert!(check_url_opener_capture("javascript:alert(1)\n", "https://example.com").is_err());

    assert!(check_clipboard_contains("hello world", "world").is_ok());
    assert!(check_clipboard_contains("hello", "missing").is_err());
    assert!(check_clipboard_contains("hello", "").is_err());

    let drafts_ok = r#"{"version":1,"data":{"d1":{"text":"answer"}}}"#;
    let drafts_bad = r#"{"version":1,"data":{"d1":{"text":"wer"}}}"#;
    assert!(check_draft_text_json(drafts_ok, "answer").is_ok());
    assert!(check_draft_text_json(drafts_bad, "answer").is_err());
}

#[test]
fn picture_checks_accept_valid_settings_and_link() {
    let blank = solid_image(1100, 780, LIGHT_BACKGROUND);
    assert!(check_picture_changed(&blank, &blank, RECT_1X, 0.5).is_err());
    assert!(
        !check_settings_open(&blank, RECT_1X)
            .expect("settings check")
            .ok
    );
    assert!(find_timeline_link_point(&blank, RECT_1X).is_err());

    let mut settings = solid_image(
        1100,
        780,
        Rgb {
            r: 100,
            g: 100,
            b: 100,
        },
    );
    paint_rect(&mut settings, 220, 120, 660, 540, LIGHT_PANEL);
    paint_rect(&mut settings, 260, 160, 160, 24, DARK_INK);
    assert!(
        check_settings_open(&settings, RECT_1X)
            .expect("settings open")
            .ok
    );
    assert!(check_picture_changed(&blank, &settings, RECT_1X, 10.0).is_ok());

    let mut with_link = painted_workspace_image();
    let link_x = (SIDEBAR_WIDTH as u32) + 80;
    let link_y = (TOP_BAR_HEIGHT as u32) + 120;
    paint_rect(&mut with_link, link_x, link_y, 60, 12, LIGHT_ACCENT);
    let found = find_timeline_link_point(&with_link, RECT_1X).expect("link found");
    assert!(found.0 >= link_x && found.0 <= link_x + 60);
    assert!(found.1 >= link_y && found.1 <= link_y + 12);

    let pts = theme_control_points(RECT_1X);
    assert!(pts.sidebar_settings.0 < SIDEBAR_WIDTH as u32);
    assert!(pts.sidebar_settings.1 > 700);
    assert!(pts.composer_center.0 > SIDEBAR_WIDTH as u32);
}

#[test]
fn scaled_welcome_home_and_sharpness_checks() {
    let rect_150 = WindowRect {
        x: 0,
        y: 0,
        width: 1650,
        height: 1170,
    };
    let blank = solid_image(1650, 1170, LIGHT_BACKGROUND);
    assert!(find_welcome_button_scaled(&blank, rect_150, 150, 1).is_err());
    assert!(
        !check_scaled_sharpness(&blank, rect_150, 150)
            .expect("sharpness")
            .ok
    );

    let mut welcome = blank.clone();
    draw_button_box(&mut welcome, 825, 360, 54, 150);
    draw_button_box(&mut welcome, 825, 460, 54, 150);
    paint_rect(&mut welcome, 760, 200, 120, 20, DARK_INK);
    let btn1 = find_welcome_button_scaled(&welcome, rect_150, 150, 1).expect("scaled button 1");
    assert_eq!(btn1.0, 825);
    assert!((480..=495).contains(&btn1.1));
    assert!(
        check_scaled_sharpness(&welcome, rect_150, 150)
            .expect("sharp")
            .ok
    );

    let mut home = blank;
    paint_rect(&mut home, 0, 54, 384, 1116, LIGHT_SIDEBAR);
    paint_rect(&mut home, 500, 300, 160, 24, DARK_INK);
    assert!(check_home_scaled(&welcome, &welcome, rect_150, 150).is_err());
    assert!(check_home_scaled(&welcome, &home, rect_150, 150).is_ok());
}

#[test]
fn scale_coordinate_and_expected_size_helpers() {
    let rect = WindowRect {
        x: 100,
        y: 50,
        width: 1100,
        height: 780,
    };
    let wl_capture = capture_rect_for_scale(BackendKind::Wayland, rect, 150, false);
    assert_eq!((wl_capture.width, wl_capture.height), (1650, 1170));
    let phys_capture = capture_rect_for_scale(
        BackendKind::Wayland,
        WindowRect {
            x: 100,
            y: 50,
            width: 1650,
            height: 1170,
        },
        150,
        true,
    );
    assert_eq!(phys_capture.width, 1650);
    assert_eq!(
        click_point_for_scale(BackendKind::Wayland, 900, 600, 150),
        (600, 400)
    );
    assert_eq!(
        click_point_for_scale(BackendKind::X11, 900, 600, 150),
        (900, 600)
    );
    assert_eq!(
        expected_window_size(BackendKind::X11, 150, true),
        (1650, 1170)
    );
    assert_eq!(
        expected_window_size(BackendKind::Wayland, 200, true),
        (2200, 1560)
    );
    assert_eq!(
        expected_window_size(BackendKind::Wayland, 200, false),
        (1100, 780)
    );
}

#[test]
fn non_black_window_rect_and_bottom_link_cluster() {
    let all_black = solid_image(400, 300, Rgb { r: 0, g: 0, b: 0 });
    assert!(find_non_black_window_rect(&all_black).is_err());
    let mut canvas = all_black;
    paint_rect(&mut canvas, 40, 20, 200, 160, LIGHT_BACKGROUND);
    let found_rect = find_non_black_window_rect(&canvas).expect("window rect");
    assert_eq!(
        (
            found_rect.x,
            found_rect.y,
            found_rect.width,
            found_rect.height
        ),
        (40, 20, 200, 160)
    );

    let mut two_links = painted_workspace_image();
    paint_rect(&mut two_links, 320, 300, 60, 12, LIGHT_ACCENT);
    paint_rect(&mut two_links, 300, 500, 80, 12, LIGHT_ACCENT);
    paint_rect(&mut two_links, 500, 500, 70, 12, LIGHT_ACCENT);
    let link_pt = find_timeline_link_point(&two_links, RECT_1X).expect("first link cluster");
    assert!(
        (300..=380).contains(&link_pt.0) && (498..=514).contains(&link_pt.1),
        "expected click inside bottom first link cluster, got {link_pt:?}"
    );
}

fn make_win(focused: bool, minimized: bool) -> WindowInfo {
    WindowInfo {
        id: "w1".to_string(),
        rect: RECT_1X,
        focused,
        urgent: false,
        minimized,
    }
}

#[test]
fn second_start_verdict_x11_strict() {
    let front = make_win(true, false);
    let minimized = make_win(false, true);
    let unfocused = make_win(false, false);

    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&front)),
        SecondStartVerdict::Passed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&minimized)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&unfocused)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, None),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, false, true, Some(&front)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, false, Some(&front)),
        SecondStartVerdict::Failed(_)
    ));
}

#[test]
fn second_start_verdict_wayland_strict() {
    let front = make_win(true, false);
    let minimized = make_win(false, true);
    let unfocused = make_win(false, false);
    let focused_min = make_win(true, true);

    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&front)),
        SecondStartVerdict::Passed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&minimized)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&unfocused)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&focused_min)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, None),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, false, true, Some(&front)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, false, Some(&front)),
        SecondStartVerdict::Failed(_)
    ));
}

#[test]
fn token_probe_parser_and_script_never_print_the_token_value() {
    assert_eq!(
        parse_launch_probe("token_present=true\n", "exit_code=0\n"),
        Ok(LaunchProbe {
            token_present: true,
            exit_code: 0,
        })
    );
    assert_eq!(
        parse_launch_probe("token_present=false\n", "exit_code=1\n"),
        Ok(LaunchProbe {
            token_present: false,
            exit_code: 1,
        })
    );
    assert!(parse_launch_probe("bad", "exit_code=0").is_err());
    assert!(parse_launch_probe("token_present=true", "bad").is_err());

    let script = build_token_probe_script(&TokenProbeScriptConfig {
        app_bin: std::path::Path::new("/tmp/raktar"),
        data_home: std::path::Path::new("/tmp/data"),
        wayland_display: "wayland-0",
        runtime_dir: std::path::Path::new("/tmp/rt"),
        path_override: None,
        token_probe_file: std::path::Path::new("/tmp/token.txt"),
        token_capture_file: std::path::Path::new("/tmp/private/labwc.token"),
        exit_probe_file: std::path::Path::new("/tmp/exit.txt"),
        stdout_log: std::path::Path::new("/tmp/out.log"),
        stderr_log: std::path::Path::new("/tmp/err.log"),
    });
    assert!(script.contains("token_present=true"));
    assert!(script.contains("token_present=false"));
    assert!(script.contains("umask 077"));
    assert!(script.contains("/tmp/private/labwc.token"));
    assert!(!script.contains("echo \"$XDG_ACTIVATION_TOKEN\""));

    let desktop = build_desktop_entry(std::path::Path::new("/tmp/labwc-second-start.sh"));
    assert!(desktop.contains("Type=Application"));
    assert!(desktop.contains("Exec=/tmp/labwc-second-start.sh"));
    assert!(!desktop.contains("StartupNotify"));
}

#[test]
fn thread_texts_clear_and_token_leak_scan_helpers() {
    assert!(check_thread_texts_cleared(r#"{"version":1,"data":{}}"#, "keep-750").is_ok());
    assert!(
        check_thread_texts_cleared(r#"{"version":1,"data":{"t1":{"text":""}}}"#, "keep-750")
            .is_ok()
    );
    assert!(
        check_thread_texts_cleared(
            r#"{"version":1,"data":{"t1":{"text":"keep-750"}}}"#,
            "keep-750"
        )
        .is_err()
    );

    assert!(bytes_contain_subslice(b"abc-secret-xyz", b"secret"));
    assert!(!bytes_contain_subslice(b"abc-clean-xyz", b"secret"));
    assert!(!bytes_contain_subslice(b"short", b"longer-needle"));
    assert!(!bytes_contain_subslice(b"abc", b""));

    let dir = std::env::temp_dir().join(format!("raktar-leak-scan-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let clean_file = dir.join("clean.log");
    let dirty_file = dir.join("dirty.log");
    std::fs::write(&clean_file, b"event=second_start_show token=present\n").expect("write clean");
    std::fs::write(&dirty_file, b"leaked real-token-value-750 here\n").expect("write dirty");
    let needles = vec![b"real-token-value-750".to_vec()];
    assert_eq!(
        scan_files_for_tokens(std::slice::from_ref(&clean_file), &needles),
        Ok(1)
    );
    let hits = scan_files_for_tokens(&[clean_file, dirty_file.clone()], &needles)
        .expect_err("expected leak hit");
    assert_eq!(hits, vec![dirty_file.display().to_string()]);

    let token_dir = dir.join("captured-tokens");
    let scan_dir = dir.join("out");
    let state_home = dir
        .join("work")
        .join("wayland-walk")
        .join("data")
        .join("raktar-code");
    std::fs::create_dir_all(&token_dir).expect("mkdir token_dir");
    std::fs::create_dir_all(&scan_dir).expect("mkdir scan_dir");
    std::fs::create_dir_all(&state_home).expect("mkdir state_home");
    std::fs::write(token_dir.join("labwc.token"), b"only-labwc-token").expect("write labwc token");
    let (loaded, missing) = load_captured_tokens(&token_dir);
    assert_eq!(loaded, vec![b"only-labwc-token".to_vec()]);
    assert_eq!(missing.len(), 1);
    let req_file = state_home.join("second-start.token");
    let fail_file = dir.join("work").join("failures.txt");
    std::fs::write(&req_file, b"state-home-entry").expect("write state file");
    std::fs::write(&fail_file, b"failure-entry").expect("write failures");
    let collected = collect_all_scan_files(&scan_dir, &dir.join("work"), &token_dir);
    assert!(collected.contains(&req_file));
    assert!(collected.contains(&fail_file));

    assert!(check_cleared_clipboard_result(Ok("sentinel".into()), "sentinel").is_ok());
    assert!(check_cleared_clipboard_result(Ok(String::new()), "sentinel").is_ok());
    assert!(check_cleared_clipboard_result(Ok("leftover".into()), "sentinel").is_err());
    assert!(
        check_cleared_clipboard_result(
            Err("clipboard read failed: Nothing is copied".into()),
            "sentinel"
        )
        .is_ok()
    );
    assert!(
        check_cleared_clipboard_result(
            Err("clipboard read failed: no compositor".into()),
            "sentinel"
        )
        .is_err()
    );

    let good_logs = vec![
        "t1 event=second_start_show token=absent".to_string(),
        "t2 event=second_start_show token=present".to_string(),
        "t3 event=second_start_wayland_activate result=sent".to_string(),
    ];
    assert!(check_activation_log_lines(&good_logs).is_ok());
    let mut bad_logs = good_logs;
    bad_logs.push("t4 event=second_start_wayland_activate result=timed_out".to_string());
    assert!(check_activation_log_lines(&bad_logs).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
