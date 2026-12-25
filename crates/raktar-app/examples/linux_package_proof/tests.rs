//! Unit tests for Linux package proof parsing, verification and CLI rules.

use raktar_app::theme::{TOP_BAR_HEIGHT, WINDOW_CONTROL_WIDTH};

use crate::parse::{
    WindowRect, close_button_point, has_server_ready_line, has_supporting_wm_check,
    parse_proc_stat_session_id, parse_xprop_cardinal, parse_xprop_string, parse_xwininfo_geometry,
    verify_archive_entries, verify_desktop_entry,
};
use crate::runner::ProofMode;
use crate::{EXIT_USAGE_ERROR, parse_run_args, run_cli};

#[test]
fn close_button_point_uses_theme_dimensions() {
    let rect = WindowRect {
        x: 100,
        y: 50,
        width: 1100,
        height: 775,
    };
    let expected_x = 100 + 1100 - (WINDOW_CONTROL_WIDTH as i32) / 2;
    let expected_y = 50 + (TOP_BAR_HEIGHT as i32) / 2;
    assert_eq!(close_button_point(rect), (expected_x, expected_y));
}

#[test]
fn parse_proc_stat_handles_parens_and_spaces_in_comm() {
    let normal = "4321 (raktar-server) S 100 200 300 0 -1";
    assert_eq!(parse_proc_stat_session_id(normal), Some(300));

    let tricky = "4321 (my ) odd ) app) S 100 200 987 0 -1";
    assert_eq!(parse_proc_stat_session_id(tricky), Some(987));

    let zombie = "4321 (raktar-server) Z 100 200 300 0 -1";
    assert_eq!(parse_proc_stat_session_id(zombie), None);

    assert_eq!(parse_proc_stat_session_id("4321 no-paren"), None);
    assert_eq!(parse_proc_stat_session_id("4321 (short) S 1"), None);
}

#[test]
fn parse_xprop_reads_pid_and_title() {
    assert_eq!(
        parse_xprop_cardinal("_NET_WM_PID(CARDINAL) = 1754\n"),
        Some(1754)
    );
    assert_eq!(parse_xprop_cardinal("_NET_WM_PID: not found."), None);

    assert_eq!(
        parse_xprop_string("_NET_WM_NAME(UTF8_STRING) = \"Raktar Code\"\n"),
        Some("Raktar Code".to_string())
    );
    assert_eq!(
        parse_xprop_string("WM_NAME(STRING) = \"Raktar Code\""),
        Some("Raktar Code".to_string())
    );
    assert_eq!(parse_xprop_string("WM_NAME: not found."), None);
}

#[test]
fn parse_xwininfo_reads_geometry_and_rejects_incomplete() {
    let sample = "\
xwininfo: Window id: 0x400001 \"Raktar Code\"
  Absolute upper-left X:  10
  Absolute upper-left Y:  24
  Width: 1100
  Height: 775
";
    assert_eq!(
        parse_xwininfo_geometry(sample),
        Some(WindowRect {
            x: 10,
            y: 24,
            width: 1100,
            height: 775,
        })
    );

    let zero_width = "\
  Absolute upper-left X:  0
  Absolute upper-left Y:  0
  Width: 0
  Height: 775
";
    assert_eq!(parse_xwininfo_geometry(zero_width), None);
    assert_eq!(parse_xwininfo_geometry("Width: 1100\n"), None);
}

#[test]
fn wm_and_server_ready_markers_match_expected_lines() {
    assert!(has_supporting_wm_check(
        "_NET_SUPPORTING_WM_CHECK(WINDOW): window id # 0x200004"
    ));
    assert!(!has_supporting_wm_check(
        "_NET_SUPPORTING_WM_CHECK: no such atom"
    ));

    assert!(has_server_ready_line(
        "{\"event\":\"server_ready\",\"port\":28173}\n"
    ));
    assert!(has_server_ready_line("{\"message\":\"server is ready\"}\n"));
    assert!(!has_server_ready_line("{\"event\":\"migrations_ready\"}\n"));
}

#[test]
fn verify_archive_entries_enforces_exact_six_files() {
    let good: Vec<String> = vec![
        "./raktar-server".to_string(),
        "raktar".to_string(),
        "LICENSE".to_string(),
        "THIRD-PARTY-LICENSES.txt".to_string(),
        "raktar-code.desktop".to_string(),
        "raktar-code.png".to_string(),
    ];
    assert!(verify_archive_entries(&good).is_ok());

    let mut with_extra = good.clone();
    with_extra.push("window_picture_check".to_string());
    assert!(verify_archive_entries(&with_extra).is_err());

    let mut with_fake_agent = good.clone();
    with_fake_agent.push("raktar-fake-agent".to_string());
    assert!(verify_archive_entries(&with_fake_agent).is_err());

    let mut missing = good;
    missing.pop();
    assert!(verify_archive_entries(&missing).is_err());
}

#[test]
fn verify_desktop_entry_checks_wm_class_and_icon() {
    let valid = "\
[Desktop Entry]
Type=Application
Name=Raktar Code
Exec=raktar
Icon=raktar-code
StartupWMClass=raktar-code
";
    assert!(verify_desktop_entry(valid).is_ok());

    let wrong_icon = valid.replace("Icon=raktar-code", "Icon=com.example.raktar");
    assert!(verify_desktop_entry(&wrong_icon).is_err());

    let missing_wm_class = valid.replace("StartupWMClass=raktar-code\n", "");
    assert!(verify_desktop_entry(&missing_wm_class).is_err());
}

#[test]
fn cli_rejects_missing_or_unknown_subcommand() {
    assert_eq!(run_cli(&[]), EXIT_USAGE_ERROR);
    assert_eq!(run_cli(&["unknown".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(run_cli(&["verify-package".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(run_cli(&["run".to_string()]), EXIT_USAGE_ERROR);
}

#[test]
fn parse_run_args_accepts_both_modes_and_rejects_bad_flags() {
    let args: Vec<String> = [
        "--mode",
        "startup",
        "--app-dir",
        "/tmp/app",
        "--check-bin",
        "/tmp/check",
        "--out-dir",
        "/tmp/out",
        "--work-dir",
        "/tmp/work",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let cfg = parse_run_args(&args).expect("valid startup args");
    assert_eq!(cfg.mode, ProofMode::Startup);

    let mut picture_args = args.clone();
    picture_args[1] = "picture".to_string();
    let picture_cfg = parse_run_args(&picture_args).expect("valid picture args");
    assert_eq!(picture_cfg.mode, ProofMode::Picture);

    let mut bad_mode = args.clone();
    bad_mode[1] = "other".to_string();
    assert!(parse_run_args(&bad_mode).is_err());

    let mut unknown_flag = args;
    unknown_flag.push("--extra".to_string());
    unknown_flag.push("1".to_string());
    assert!(parse_run_args(&unknown_flag).is_err());
}
