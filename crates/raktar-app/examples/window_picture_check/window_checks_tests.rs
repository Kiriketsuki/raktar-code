//! Unit tests with wrong and right pictures for every Step 2 Linux window check.

use raktar_app::theme::LIGHT_PALETTE;

use crate::checks::{
    LIGHT_BACKGROUND, LIGHT_BORDER, LIGHT_SIDEBAR, SIDEBAR_WIDTH_PX, TOP_BAR_HEIGHT_PX,
};
use crate::image::{Rgb, RgbImage, WindowRect};
use crate::window_checks::{
    ADD_STEP_PANEL_WIDTH_PX, ButtonsExpectation, LIGHT_PANEL, MAIN_CONTENT_PADDING_PX,
    NOTICE_MAX_WIDTH_PX, NOTICE_RIGHT_GAP_PX, NOTICE_TOP_PX, SavedPlacementMode,
    WINDOW_CONTROL_WIDTH_PX, check_bar_touches_edges, check_no_black_border, check_notice_present,
    check_saved_placement_json, check_top_bar_buttons, find_add_project_button,
    find_choose_folder_button, text_has_marker,
};
use crate::{EXIT_CHECK_FAILED, EXIT_USAGE_ERROR, run_cli};

const SCREEN_W: u32 = 1280;
const SCREEN_H: u32 = 800;
const WIN_RECT: WindowRect = WindowRect {
    x: 40,
    y: 20,
    width: 1100,
    height: 760,
};
const LIGHT_FOREGROUND: Rgb = Rgb::from_hex(LIGHT_PALETTE.foreground);
const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
const DIM_BG: Rgb = Rgb {
    r: 123,
    g: 123,
    b: 124,
};

struct TestCanvas {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl TestCanvas {
    fn solid(width: u32, height: u32, color: Rgb) -> Self {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for _ in 0..(width * height) {
            rgb.push(color.r);
            rgb.push(color.g);
            rgb.push(color.b);
        }
        Self { width, height, rgb }
    }

    fn set_pixel(&mut self, x: u32, y: u32, color: Rgb) {
        if x < self.width && y < self.height {
            let idx = ((y * self.width + x) * 3) as usize;
            if let Some(slot) = self.rgb.get_mut(idx..idx + 3) {
                slot.copy_from_slice(&[color.r, color.g, color.b]);
            }
        }
    }

    fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, color: Rgb) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set_pixel(x, y, color);
            }
        }
    }

    fn draw_bordered_box(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, fill: Rgb) {
        self.fill_rect(x0, y0, x1, y1, fill);
        for x in x0..=x1 {
            self.set_pixel(x, y0, LIGHT_BORDER);
            self.set_pixel(x, y1, LIGHT_BORDER);
        }
        for y in y0..=y1 {
            self.set_pixel(x0, y, LIGHT_BORDER);
            self.set_pixel(x1, y, LIGHT_BORDER);
        }
    }

    fn draw_top_bar(&mut self, rect: WindowRect, inset: u32, button_count: u32) {
        let x0 = rect.x as u32 + inset;
        let y0 = rect.y as u32 + inset;
        let x1 = rect.x as u32 + rect.width - inset - 1;
        let y1 = y0 + TOP_BAR_HEIGHT_PX - 1;
        self.fill_rect(x0, y0, x1, y1, LIGHT_PANEL);
        for x in x0..=x1 {
            self.set_pixel(x, y1, LIGHT_BORDER);
        }
        for slot in 0..button_count {
            let slot_right = x1 + 1 - slot * WINDOW_CONTROL_WIDTH_PX;
            let cx = slot_right - WINDOW_CONTROL_WIDTH_PX / 2;
            let cy = y0 + TOP_BAR_HEIGHT_PX / 2;
            self.fill_rect(cx - 4, cy - 1, cx + 4, cy + 1, LIGHT_FOREGROUND);
        }
    }

    fn into_image(self) -> RgbImage {
        RgbImage::from_rgb(self.width, self.height, self.rgb).expect("synthetic image")
    }
}

fn home_with_add_project_button() -> RgbImage {
    let mut canvas = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    canvas.draw_top_bar(WIN_RECT, 0, 0);
    canvas.fill_rect(
        WIN_RECT.x as u32,
        WIN_RECT.y as u32 + TOP_BAR_HEIGHT_PX,
        WIN_RECT.x as u32 + SIDEBAR_WIDTH_PX - 1,
        WIN_RECT.y as u32 + WIN_RECT.height - 1,
        LIGHT_SIDEBAR,
    );
    let main_w = WIN_RECT.width - SIDEBAR_WIDTH_PX;
    let cx = WIN_RECT.x as u32 + SIDEBAR_WIDTH_PX + main_w / 2;
    let cy = WIN_RECT.y as u32 + 400;
    canvas.draw_bordered_box(cx - 50, cy - 16, cx + 50, cy + 16, LIGHT_PANEL);
    canvas.into_image()
}

fn add_step_modal_canvas() -> TestCanvas {
    let mut canvas = TestCanvas::solid(SCREEN_W, SCREEN_H, DIM_BG);
    let panel_left = WIN_RECT.x as u32 + (WIN_RECT.width - ADD_STEP_PANEL_WIDTH_PX) / 2;
    let panel_top = WIN_RECT.y as u32 + 280;
    canvas.draw_bordered_box(
        panel_left,
        panel_top,
        panel_left + ADD_STEP_PANEL_WIDTH_PX - 1,
        panel_top + 180,
        LIGHT_PANEL,
    );
    let btn_left = panel_left + MAIN_CONTENT_PADDING_PX + 1;
    let field_top = panel_top + 56;
    canvas.draw_bordered_box(
        btn_left,
        field_top,
        btn_left + 320,
        field_top + 32,
        LIGHT_PANEL,
    );
    let folder_top = field_top + 40;
    canvas.draw_bordered_box(
        btn_left,
        folder_top,
        btn_left + 120,
        folder_top + 32,
        LIGHT_PANEL,
    );
    canvas
}

fn add_step_with_notice() -> RgbImage {
    let mut canvas = add_step_modal_canvas();
    let x1 = WIN_RECT.x as u32 + WIN_RECT.width - NOTICE_RIGHT_GAP_PX - 1;
    let x0 = x1 + 1 - NOTICE_MAX_WIDTH_PX;
    let y0 = WIN_RECT.y as u32 + NOTICE_TOP_PX;
    let y1 = y0 + 44;
    canvas.draw_bordered_box(x0, y0, x1, y1, LIGHT_PANEL);
    canvas.fill_rect(x0 + 16, y0 + 18, x0 + 160, y0 + 24, LIGHT_FOREGROUND);
    canvas.into_image()
}

#[test]
fn top_bar_buttons_passes_and_fails_on_wrong_pictures() {
    let mut with_three = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    with_three.draw_top_bar(WIN_RECT, 1, 3);
    let with_three_img = with_three.into_image();
    assert!(
        check_top_bar_buttons(&with_three_img, WIN_RECT, ButtonsExpectation::Present)
            .expect("present")
            .ok
    );
    assert!(
        !check_top_bar_buttons(&with_three_img, WIN_RECT, ButtonsExpectation::Absent)
            .expect("absent fails when buttons show")
            .ok
    );

    let mut with_two = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    with_two.draw_top_bar(WIN_RECT, 1, 2);
    assert!(
        !check_top_bar_buttons(
            &with_two.into_image(),
            WIN_RECT,
            ButtonsExpectation::Present
        )
        .expect("two buttons fail")
        .ok
    );

    let mut clean_bar = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    clean_bar.draw_top_bar(WIN_RECT, 0, 0);
    let clean_img = clean_bar.into_image();
    assert!(
        check_top_bar_buttons(&clean_img, WIN_RECT, ButtonsExpectation::Absent)
            .expect("absent passes")
            .ok
    );
    assert!(
        !check_top_bar_buttons(&clean_img, WIN_RECT, ButtonsExpectation::Present)
            .expect("present fails on empty bar")
            .ok
    );

    let dark = TestCanvas::solid(SCREEN_W, SCREEN_H, BLACK).into_image();
    assert!(
        !check_top_bar_buttons(&dark, WIN_RECT, ButtonsExpectation::Present)
            .expect("dark fails present")
            .ok
    );
    assert!(
        !check_top_bar_buttons(&dark, WIN_RECT, ButtonsExpectation::Absent)
            .expect("dark fails absent")
            .ok
    );
}

#[test]
fn no_black_border_rejects_black_edge_and_accepts_clean_window() {
    let mut clean = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    clean.draw_top_bar(WIN_RECT, 0, 0);
    let clean_report = check_no_black_border(&clean.into_image(), WIN_RECT).expect("clean");
    assert!(clean_report.ok);
    assert_eq!(clean_report.dark_pixels, 0);

    let mut bordered = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    bordered.draw_top_bar(WIN_RECT, 0, 0);
    bordered.fill_rect(
        WIN_RECT.x as u32,
        WIN_RECT.y as u32,
        WIN_RECT.x as u32 + WIN_RECT.width - 1,
        WIN_RECT.y as u32,
        BLACK,
    );
    let bad_report = check_no_black_border(&bordered.into_image(), WIN_RECT).expect("bad border");
    assert!(!bad_report.ok);
    assert!(bad_report.dark_pixels >= WIN_RECT.width as usize);
}

#[test]
fn add_project_button_finds_home_button_and_rejects_welcome_or_blank() {
    let home = home_with_add_project_button();
    let found = find_add_project_button(&home, WIN_RECT).expect("home add button");
    assert!(found.ok);
    assert_eq!(
        found.center,
        Some((WIN_RECT.x as u32 + 678, WIN_RECT.y as u32 + 400))
    );

    let mut no_sidebar = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    no_sidebar.draw_bordered_box(340, 300, 890, 336, LIGHT_PANEL);
    let welcome_like =
        find_add_project_button(&no_sidebar.into_image(), WIN_RECT).expect("welcome");
    assert!(!welcome_like.ok);

    let blank = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND).into_image();
    assert!(!find_add_project_button(&blank, WIN_RECT).expect("blank").ok);
}

#[test]
fn choose_folder_button_finds_bottom_button_and_rejects_home() {
    let modal = add_step_modal_canvas().into_image();
    let found = find_choose_folder_button(&modal, WIN_RECT).expect("choose folder");
    assert!(found.ok);
    let expected_x = WIN_RECT.x as u32
        + (WIN_RECT.width - ADD_STEP_PANEL_WIDTH_PX) / 2
        + MAIN_CONTENT_PADDING_PX
        + 40;
    assert_eq!(found.center, Some((expected_x, WIN_RECT.y as u32 + 392)));

    let home = home_with_add_project_button();
    assert!(
        !find_choose_folder_button(&home, WIN_RECT)
            .expect("home fails")
            .ok
    );
}

#[test]
fn notice_present_requires_diff_panel_border_and_text_ink() {
    let before = add_step_modal_canvas().into_image();
    let after = add_step_with_notice();
    assert!(
        check_notice_present(&before, &after, WIN_RECT)
            .expect("valid notice")
            .ok
    );
    assert!(
        !check_notice_present(&before, &before, WIN_RECT)
            .expect("unchanged fails")
            .ok
    );

    let blank_white = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_PANEL).into_image();
    assert!(
        !check_notice_present(&before, &blank_white, WIN_RECT)
            .expect("blank white without border or ink fails")
            .ok
    );
}

#[test]
fn log_has_marker_matches_only_present_non_empty_marker() {
    let log = "2026-12-25T10:00:00Z event=folder_dialog_failed reason=unavailable\n";
    assert_eq!(text_has_marker(log, "event=folder_dialog_failed"), Some(1));
    assert_eq!(text_has_marker(log, "event=other"), None);
    assert_eq!(text_has_marker(log, ""), None);
}

#[test]
fn new_cli_subcommands_return_usage_and_failure_codes() {
    assert_eq!(run_cli(&["top-bar-buttons".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(
        run_cli(&[
            "top-bar-buttons".to_string(),
            "missing.png".to_string(),
            "wrong".to_string(),
            "0".to_string(),
            "0".to_string(),
            "1100".to_string(),
            "760".to_string()
        ]),
        EXIT_USAGE_ERROR
    );
    assert_eq!(run_cli(&["no-black-border".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(
        run_cli(&["bar-touches-edges".to_string()]),
        EXIT_USAGE_ERROR
    );
    assert_eq!(run_cli(&["saved-placement".to_string()]), EXIT_USAGE_ERROR);
    assert_eq!(
        run_cli(&[
            "log-has-marker".to_string(),
            "event=folder_dialog_failed".to_string(),
            "missing.log".to_string()
        ]),
        EXIT_CHECK_FAILED
    );
}

#[test]
fn bar_touches_edges_passes_flush_bar_and_rejects_bordered_or_inset_bar() {
    let mut flush = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    flush.draw_top_bar(WIN_RECT, 0, 3);
    assert!(
        check_bar_touches_edges(&flush.into_image(), WIN_RECT)
            .expect("flush")
            .ok
    );

    let mut inset = TestCanvas::solid(SCREEN_W, SCREEN_H, LIGHT_BACKGROUND);
    inset.draw_top_bar(WIN_RECT, 1, 3);
    assert!(
        !check_bar_touches_edges(&inset.into_image(), WIN_RECT)
            .expect("inset fails")
            .ok
    );
}

#[test]
fn saved_placement_json_checks_mode_size_tolerance_and_rejects_bad_records() {
    let wl = r#"{"width":960,"height":660,"maximized":false}"#;
    assert!(
        check_saved_placement_json(wl, SavedPlacementMode::SizeOnly, 960, 660, false, 2)
            .expect("wl ok")
            .ok
    );
    assert!(
        !check_saved_placement_json(wl, SavedPlacementMode::WithPos, 960, 660, false, 2)
            .expect("missing xy fails")
            .ok
    );
    assert!(
        !check_saved_placement_json(wl, SavedPlacementMode::SizeOnly, 963, 660, false, 2)
            .expect("outside tol fails")
            .ok
    );

    let x11 = r#"{"x":40,"y":20,"width":1000,"height":700,"maximized":true}"#;
    assert!(
        check_saved_placement_json(x11, SavedPlacementMode::WithPos, 1000, 700, true, 2)
            .expect("x11 ok")
            .ok
    );
    assert!(
        !check_saved_placement_json(x11, SavedPlacementMode::SizeOnly, 1000, 700, true, 2)
            .expect("xy on wayland fails")
            .ok
    );
    assert!(
        check_saved_placement_json(
            r#"{"width":960,"height":660,"maximized":false,"extra":1}"#,
            SavedPlacementMode::SizeOnly,
            960,
            660,
            false,
            2,
        )
        .is_err()
    );
}
