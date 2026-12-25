//! Unit tests covering every check of linux_walk with both valid and wrong pictures/states.

use raktar_app::preferences::ClockFormat;
use raktar_app::theme::{SIDEBAR_WIDTH, TOP_BAR_HEIGHT};
use serde_json::json;

use crate::backend::{BackendKind, WindowInfo, find_sway_node, parse_proc_sid, parse_xwininfo};
use crate::checks::{LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::picture_checks::{
    LIGHT_ACCENT, LIGHT_DANGER, check_home_scaled, check_no_copy_error_banner,
    check_no_welcome_gate, check_picture_changed, check_scaled_sharpness, check_settings_open,
    check_workspace_painted, find_non_black_window_rect, find_timeline_link_point,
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
use crate::walk_lifecycle::{GAP_750_CLOSED_MSG, SecondStartVerdict, evaluate_second_start};
use crate::walk_scale::{capture_rect_for_scale, click_point_for_scale};
use crate::window_checks::LIGHT_PANEL;

fn solid_image(width: u32, height: u32, color: Rgb) -> RgbImage {
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for _ in 0..(width * height) {
        rgb.push(color.r);
        rgb.push(color.g);
        rgb.push(color.b);
    }
    RgbImage::from_rgb(width, height, rgb).expect("solid image")
}

fn paint_rect(img: &mut RgbImage, x0: u32, y0: u32, w: u32, h: u32, color: Rgb) {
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

fn draw_button_box(img: &mut RgbImage, cx: u32, top: u32, height: u32, half_w: u32) {
    let x0 = cx.saturating_sub(half_w);
    paint_rect(img, x0, top, half_w * 2, 1, LIGHT_BORDER);
    paint_rect(img, x0, top + height, half_w * 2, 1, LIGHT_BORDER);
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
fn store_checks_accept_good_state_and_reject_wrong_state() {
    let empty = StoreSnapshot::default();
    assert!(check_agent_ready(&empty, "/bin/fake", "--by-hand=/tmp").is_err());
    assert!(check_project_added(&empty, "/tmp/project").is_err());
    assert!(check_answer_completed(&empty).is_err());
    assert!(check_permission_mode(&empty, "ask_first").is_err());
    assert!(check_pending_approval(&empty, 1).is_err());
    assert!(check_approval_resolved(&empty, "approve", "You said yes.", 2).is_err());
    assert!(check_run_waiting(&empty, 4).is_err());
    assert!(check_run_stopped(&empty, 4).is_err());

    let good = StoreSnapshot {
        projects: vec![ProjectFact {
            workspace_root: "/tmp/project".into(),
        }],
        threads: vec![ThreadFact {
            permission_mode: "ask_first".into(),
        }],
        runs: vec![
            RunFact {
                status: "completed".into(),
            },
            RunFact {
                status: "completed".into(),
            },
            RunFact {
                status: "running".into(),
            },
            RunFact {
                status: "interrupted".into(),
            },
        ],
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
        messages: vec![
            MessageFact {
                role: "assistant".into(),
                text: "This answer shows **bold** and https://example.com".into(),
            },
            MessageFact {
                role: "assistant".into(),
                text: "You said yes.".into(),
            },
            MessageFact {
                role: "assistant".into(),
                text: "Waiting for the stop.".into(),
            },
        ],
        agent_settings: vec![AgentSettingsFact {
            enabled: true,
            executable: "/bin/fake".into(),
            arguments: vec!["--by-hand=/tmp".into()],
        }],
        provider_records: vec![ProviderRecordFact {
            status: "ready".into(),
        }],
    };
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
fn picture_checks_reject_wrong_pictures_and_accept_valid_ones() {
    let rect = WindowRect {
        x: 0,
        y: 0,
        width: 1100,
        height: 780,
    };
    let blank = solid_image(1100, 780, LIGHT_BACKGROUND);
    assert!(check_picture_changed(&blank, &blank, rect, 0.5).is_err());
    assert!(
        !check_settings_open(&blank, rect)
            .expect("settings check")
            .ok
    );
    assert!(find_timeline_link_point(&blank, rect).is_err());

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
    assert!(
        check_settings_open(&settings, rect)
            .expect("settings open")
            .ok
    );
    assert!(check_picture_changed(&blank, &settings, rect, 10.0).is_ok());

    let mut with_link = blank.clone();
    let link_x = (SIDEBAR_WIDTH as u32) + 80;
    let link_y = (TOP_BAR_HEIGHT as u32) + 120;
    paint_rect(&mut with_link, link_x, link_y, 60, 12, LIGHT_ACCENT);
    let found = find_timeline_link_point(&with_link, rect).expect("link found");
    assert!(found.0 >= link_x && found.0 <= link_x + 60);
    assert!(found.1 >= link_y && found.1 <= link_y + 12);

    let pts = theme_control_points(rect);
    assert!(pts.sidebar_settings.0 < SIDEBAR_WIDTH as u32);
    assert!(pts.sidebar_settings.1 > 700);
    assert!(pts.composer_center.0 > SIDEBAR_WIDTH as u32);
}

#[test]
fn scaled_welcome_home_and_sharpness_checks_reject_wrong_pictures() {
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
    paint_rect(
        &mut welcome,
        760,
        200,
        120,
        20,
        Rgb {
            r: 30,
            g: 30,
            b: 30,
        },
    );
    let btn1 = find_welcome_button_scaled(&welcome, rect_150, 150, 1).expect("scaled button 1");
    assert_eq!(btn1.0, 825);
    assert!((480..=495).contains(&btn1.1));
    assert!(
        check_scaled_sharpness(&welcome, rect_150, 150)
            .expect("sharp")
            .ok
    );

    let mut home = blank.clone();
    paint_rect(&mut home, 0, 54, 384, 1116, LIGHT_SIDEBAR);
    assert!(check_home_scaled(&welcome, &welcome, rect_150, 150).is_err());
    assert!(check_home_scaled(&welcome, &home, rect_150, 150).is_ok());
    assert!(
        check_no_welcome_gate(
            &home,
            WindowRect {
                x: 0,
                y: 0,
                width: 1100,
                height: 780
            }
        )
        .is_ok()
    );

    let wl_capture = capture_rect_for_scale(
        BackendKind::Wayland,
        WindowRect {
            x: 100,
            y: 50,
            width: 1100,
            height: 780,
        },
        150,
        false,
    );
    assert_eq!(wl_capture.width, 1650);
    assert_eq!(wl_capture.height, 1170);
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

    let all_black = solid_image(400, 300, Rgb { r: 0, g: 0, b: 0 });
    assert!(find_non_black_window_rect(&all_black).is_err());
    let mut canvas = all_black;
    paint_rect(&mut canvas, 40, 20, 200, 160, LIGHT_BACKGROUND);
    let found_rect = find_non_black_window_rect(&canvas).expect("window rect");
    assert_eq!(found_rect.x, 40);
    assert_eq!(found_rect.y, 20);
    assert_eq!(found_rect.width, 200);
    assert_eq!(found_rect.height, 160);

    // Two blue links on the bottom link row below a blue code line must pick the first bottom link.
    let rect_1x = WindowRect {
        x: 0,
        y: 0,
        width: 1100,
        height: 780,
    };
    let mut two_links = solid_image(1100, 780, LIGHT_BACKGROUND);
    paint_rect(&mut two_links, 320, 300, 60, 12, LIGHT_ACCENT);
    paint_rect(&mut two_links, 300, 500, 80, 12, LIGHT_ACCENT);
    paint_rect(&mut two_links, 500, 500, 70, 12, LIGHT_ACCENT);
    let link_pt = find_timeline_link_point(&two_links, rect_1x).expect("first link cluster");
    assert!(
        (300..=380).contains(&link_pt.0) && (498..=514).contains(&link_pt.1),
        "expected click inside bottom first link cluster (300..=380, 498..=514), got {link_pt:?}"
    );

    // Workspace painted rejects a solid black image and accepts a painted workspace.
    let black_win = solid_image(1100, 780, Rgb { r: 0, g: 0, b: 0 });
    assert!(check_workspace_painted(&black_win, rect_1x).is_err());
    let mut painted = solid_image(1100, 780, LIGHT_BACKGROUND);
    paint_rect(&mut painted, 0, 36, 240, 744, LIGHT_SIDEBAR);
    assert!(check_workspace_painted(&painted, rect_1x).is_ok());

    // Copy error banner check rejects a red danger banner in the top timeline band.
    assert!(check_no_copy_error_banner(&painted, rect_1x).is_ok());
    let mut with_banner = painted;
    paint_rect(&mut with_banner, 300, 80, 200, 4, LIGHT_DANGER);
    assert!(check_no_copy_error_banner(&with_banner, rect_1x).is_err());
}

#[test]
fn backend_parsers_handle_valid_and_wrong_outputs() {
    let xwi = "Absolute upper-left X:  12\nAbsolute upper-left Y:  34\nWidth: 1100\nHeight: 780\n";
    let rect = parse_xwininfo(xwi).expect("xwininfo");
    assert_eq!(
        rect,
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
fn second_start_verdict_covers_x11_strict_and_wayland_gap_750_outcomes() {
    let rect = WindowRect {
        x: 90,
        y: 20,
        width: 1100,
        height: 780,
    };
    let front = WindowInfo {
        id: "w1".to_string(),
        rect,
        focused: true,
        urgent: false,
        minimized: false,
    };
    let minimized = WindowInfo {
        id: "w1".to_string(),
        rect: WindowRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        },
        focused: false,
        urgent: false,
        minimized: true,
    };
    let unfocused_visible = WindowInfo {
        id: "w1".to_string(),
        rect,
        focused: false,
        urgent: false,
        minimized: false,
    };
    let focused_minimized = WindowInfo {
        id: "w1".to_string(),
        rect,
        focused: true,
        urgent: false,
        minimized: true,
    };

    // X11 stays strict: passes only when restored to front, alive, and second start exited 0.
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&front)),
        SecondStartVerdict::Passed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&minimized)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::X11, true, true, Some(&unfocused_visible)),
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

    // Wayland known gap #750: passes only when exit 0, first alive, and window still minimized.
    match evaluate_second_start(BackendKind::Wayland, true, true, Some(&minimized)) {
        SecondStartVerdict::KnownGap750(msg) => {
            assert!(msg.contains("#750"), "summary must name #750: {msg}");
        }
        other => panic!("expected KnownGap750, got {other:?}"),
    }
    // Wayland window coming to front MUST fail with exact reminder to remove gap #750.
    assert_eq!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&front)),
        SecondStartVerdict::Failed(GAP_750_CLOSED_MSG.to_string())
    );
    // Any other Wayland wrong state fails.
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&unfocused_visible)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, Some(&focused_minimized)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, true, None),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, false, true, Some(&minimized)),
        SecondStartVerdict::Failed(_)
    ));
    assert!(matches!(
        evaluate_second_start(BackendKind::Wayland, true, false, Some(&minimized)),
        SecondStartVerdict::Failed(_)
    ));
}
