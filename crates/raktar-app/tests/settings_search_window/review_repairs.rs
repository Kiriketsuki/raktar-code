//! GPUI window tests for review repairs M2 to M6, L2 and L3.

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use raktar_app::catalog_data::{ProjectRow, ThreadRow};
use raktar_app::control_hint::active_control_hint_text;
use raktar_app::control_hint_rule::HINT_HOVER_DELAY;
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_search_texts as search_texts;
use raktar_app::settings_texts;
use raktar_app::work_panel_view::WORK_PANEL_TOGGLE_ID;
use raktar_client::CatalogPhase;

use super::{
    FRAME_DRAW_LIMIT, QUERY_CLOCK, ROW_CLOCK_ID, SCREEN_ID, SHORT_WIDTH, THRESHOLD_HEIGHT,
    THRESHOLD_NARROW, WIDE_HEIGHT, click_selector, focused_handle, open_app, open_settings,
    resize_and_draw, search_field_focused, search_query, support, type_in_search_box,
    with_main_view,
};

const PLACE_TOLERANCE: f32 = 1.0;
const NAV_SCROLL_BAR_ID: &str = "scroll-bar-settings-nav";
const SHORT_NAV_HEIGHT: i32 = 360;
const SHORT_NARROW_HEIGHT: i32 = 260;
const RIGHT_EDGE_INSET: f32 = 6.0;
const QUERY_THE: &str = "the";
const LANGUAGE_SYSTEM_ID: &str = "settings-language-system";

fn assert_focus_is_rendered(visual: &mut VisualTestContext) {
    let handle = focused_handle(visual).expect("focused handle");
    assert!(
        visual.update(|window, _| handle.is_rendered(window)),
        "focus landed on an unrendered handle",
    );
}

#[gpui::test]
fn m2_tab_in_cleared_narrow_overlay_stays_on_search_field_never_stale_result(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_app(cx, "m2-stale-tab", THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    super::reopen_settings(&mut visual, window);
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    visual.simulate_input(QUERY_CLOCK);
    support::draw(&mut visual);

    // Clear via Escape (overlay stays open) and press Tab: focus must stay on search field.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    assert!(search_field_focused(&mut visual, window));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));
    assert_focus_is_rendered(&mut visual);

    // Select a result in narrow overlay, reopen empty overlay, and press Tab.
    visual.simulate_input(QUERY_CLOCK);
    support::draw(&mut visual);
    let result_id = search_texts::result_element_id(ROW_CLOCK_ID);
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());

    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(search_field_focused(&mut visual, window));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));
    assert_focus_is_rendered(&mut visual);
}

#[gpui::test]
fn m3_nav_scrollbar_stays_below_search_box_and_narrow_trigger(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "m3-nav-bar", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_THE);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    let search_box =
        support::bounds_of(&mut visual, search_texts::SEARCH_BOX_ID).expect("search box bounds");
    let nav_bar = support::bounds_of(&mut visual, NAV_SCROLL_BAR_ID).expect("nav scroll bar");
    assert!(
        nav_bar.origin.y.as_f32() >= search_box.bottom().as_f32() - PLACE_TOLERANCE,
        "nav scroll bar overlaps search box: bar={nav_bar:?} search_box={search_box:?}",
    );

    // Clicking the right 6 px of the search box focuses the field instead of the scroll bar.
    click_selector(&mut visual, LANGUAGE_SYSTEM_ID);
    assert!(!search_field_focused(&mut visual, window));
    let right_click = point(
        search_box.right() - px(RIGHT_EDGE_INSET),
        search_box.center().y,
    );
    visual.simulate_click(right_click, Modifiers::none());
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));

    // In a short narrow window, the scroll bar stays below the search icon trigger.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    resize_and_draw(&mut visual, THRESHOLD_NARROW, SHORT_NARROW_HEIGHT);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let trigger = support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID)
        .expect("narrow trigger bounds");
    let narrow_bar = support::bounds_of(&mut visual, NAV_SCROLL_BAR_ID).expect("narrow nav bar");
    assert!(
        narrow_bar.origin.y.as_f32() >= trigger.bottom().as_f32() - PLACE_TOLERANCE,
        "narrow nav bar overlaps trigger: bar={narrow_bar:?} trigger={trigger:?}",
    );
    let trigger_right = point(trigger.right() - px(RIGHT_EDGE_INSET), trigger.center().y);
    visual.simulate_click(trigger_right, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
}

const NAV_SCROLL_ID: &str = "settings-nav-scroll";
const NAV_PROVIDERS_ID: &str = "settings-nav-providers";
const RESULT_COUNT_THE: usize = 10;
const PAGE_COUNT_ALL: usize = 5;

fn assert_row_inside_nav_scroll(visual: &mut VisualTestContext, selector: &str) {
    let nav = support::bounds_of(visual, NAV_SCROLL_ID).expect("nav scroll bounds");
    let row = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("expected bounds for {selector}"));
    assert!(
        row.origin.y.as_f32() >= nav.origin.y.as_f32() - PLACE_TOLERANCE
            && row.bottom().as_f32() <= nav.bottom().as_f32() + PLACE_TOLERANCE,
        "{selector} outside nav scroll viewport: row={row:?} nav={nav:?}",
    );
}

#[gpui::test]
fn m4_tab_through_wide_results_and_pages_scrolls_focused_row_into_view(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_app(cx, "m4-tab-scroll", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_THE);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    // Tab through all 10 results so the lowest result (Environment variables) takes focus.
    for _ in 0..RESULT_COUNT_THE {
        support::press(&mut visual, "tab");
        support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    }
    let last_result = search_texts::result_element_id(raktar_app::providers_page::ROW_VARIABLES_ID);
    assert_row_inside_nav_scroll(&mut visual, &last_result);

    // Continue tabbing into the 5 page entries below the results so Providers enters view.
    for _ in 0..PAGE_COUNT_ALL {
        support::press(&mut visual, "tab");
        support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    }
    assert_row_inside_nav_scroll(&mut visual, NAV_PROVIDERS_ID);
}

const DIALOG_CONFIRM_ID: &str = "dialog-confirm";
const RESTORE_BUTTON_ID: &str = "settings-restore-defaults";
const PROVIDERS_RESET_BUTTON_ID: &str = "providers-settings-reset-button";
const QUERY_EXECUTABLE: &str = "executable";
const RESIZE_WIDE_WIDTH: i32 = 1000;

fn connect_rejected_settings_env(visual: &mut VisualTestContext, window: gpui::AnyWindowHandle) {
    let snapshot = raktar_app::shell_runner::ShellSnapshot {
        view: raktar_app::local_connection::LocalConnectionView {
            state: raktar_client::ConnectionState::Connected,
            reason: None,
            identity: Some("env-1".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    let env = raktar_app::environment_data::EnvironmentViewData::Live(std::sync::Arc::new(
        raktar_app::environment_parts::EnvironmentParts {
            environment_profile: std::sync::Arc::new(serde_json::json!({
                "environment_identity": "env-1",
                "display_name": "Work"
            })),
            server_settings: std::sync::Arc::new(serde_json::json!({
                "display_name": "Work",
                "problem": {
                    "kind": raktar_wire::SETTINGS_FILE_REJECTED,
                    "message": "Invalid settings file"
                }
            })),
            keyboard_bindings: std::sync::Arc::new(
                raktar_app::environment_bindings::KeyboardBindings::default(),
            ),
            provider_records: std::sync::Arc::new(serde_json::json!([])),
            local_agent_settings: std::sync::Arc::new(Vec::new()),
            startup_report: std::sync::Arc::new(None),
        },
    ));
    super::with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            raktar_app::shell_runner::ShellEvent::Snapshot(snapshot),
            std::time::Duration::ZERO,
            cx,
        );
        view.apply_environment_data(env, cx);
        view.poll_at(std::time::Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn assert_restore_dialog_resize_escape(
    visual: &mut VisualTestContext,
    window: gpui::AnyWindowHandle,
) {
    visual.update(|_, app| {
        app.set_global(
            raktar_app::preferences::DevicePreferences::defaults()
                .with_appearance_mode(raktar_app::preferences::AppearanceMode::Dark),
        );
    });
    resize_and_draw(visual, RESIZE_WIDE_WIDTH, THRESHOLD_HEIGHT);
    super::reopen_settings(visual, window);
    type_in_search_box(visual, QUERY_CLOCK);
    click_selector(visual, RESTORE_BUTTON_ID);
    assert!(support::bounds_of(visual, DIALOG_CONFIRM_ID).is_some());

    // Resize narrow with dialog open: overlay stays closed, no hidden query steals Escape.
    resize_and_draw(visual, THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, DIALOG_CONFIRM_ID).is_none());
    assert!(support::bounds_of(visual, super::SCREEN_ID).is_some());
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, super::SCREEN_ID).is_none());

    // Resize narrow then wide while dialog stays open: Escape closes dialog before query.
    resize_and_draw(visual, RESIZE_WIDE_WIDTH, THRESHOLD_HEIGHT);
    super::reopen_settings(visual, window);
    type_in_search_box(visual, QUERY_CLOCK);
    click_selector(visual, RESTORE_BUTTON_ID);
    resize_and_draw(visual, THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    resize_and_draw(visual, RESIZE_WIDE_WIDTH, THRESHOLD_HEIGHT);
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, DIALOG_CONFIRM_ID).is_none());
    assert_eq!(super::search_query(visual, window), QUERY_CLOCK);
}

#[gpui::test]
fn m5_resize_across_768_with_dialog_open_keeps_escape_order_and_no_hidden_query(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_app(cx, "m5-resize-dialog", RESIZE_WIDE_WIDTH, THRESHOLD_HEIGHT);
    connect_rejected_settings_env(&mut visual, window);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_EXECUTABLE);
    let exec_result =
        search_texts::result_element_id(raktar_app::providers_page::ROW_EXECUTABLE_ID);
    click_selector(&mut visual, &exec_result);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    click_selector(&mut visual, PROVIDERS_RESET_BUTTON_ID);
    assert!(support::bounds_of(&mut visual, DIALOG_CONFIRM_ID).is_some());

    // Resize below 768 px while external reset dialog is open: overlay stays closed, text stays.
    resize_and_draw(&mut visual, THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert_eq!(super::search_query(&mut visual, window), QUERY_EXECUTABLE);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, DIALOG_CONFIRM_ID).is_none());
    assert!(support::bounds_of(&mut visual, super::SCREEN_ID).is_some());

    // Icon opens the kept search text later.
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    assert_eq!(super::search_query(&mut visual, window), QUERY_EXECUTABLE);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);

    assert_restore_dialog_resize_escape(&mut visual, window);
}

const PROVIDERS_CHECK_ID: &str = "providers-check";
const QUERY_VARIABLES: &str = "variables";
const SCROLL_WHEEL_UP_PX: f32 = 1200.0;

#[gpui::test]
fn m6_disconnected_providers_jump_expires_and_never_fires_on_reconnect(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "m6-expire-jump", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_VARIABLES);
    let var_result = search_texts::result_element_id(raktar_app::providers_page::ROW_VARIABLES_ID);
    click_selector(&mut visual, &var_result);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(&mut visual, PROVIDERS_CHECK_ID).is_none());
    assert_eq!(search_query(&mut visual, window), QUERY_VARIABLES);

    // Reconnect without clearing search: expire_after_layout_of already dropped the jump.
    super::connect_local(&mut visual, window);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let header = support::bounds_of(&mut visual, super::HEADER_ID).expect("header bounds");
    let screen = support::bounds_of(&mut visual, super::SCREEN_ID).expect("screen bounds");
    let check = support::bounds_of(&mut visual, PROVIDERS_CHECK_ID).expect("providers check");
    super::assert_below_header_in_screen(PROVIDERS_CHECK_ID, check, header, screen);

    // Selecting the result while connected jumps to Environment variables.
    click_selector(&mut visual, &var_result);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let row = support::bounds_of(&mut visual, raktar_app::providers_page::ROW_VARIABLES_ID)
        .expect("variables row");
    super::assert_below_header_in_screen("providers-variables", row, header, screen);

    // Scrolling back up with the wheel stays at the top across later redraws.
    visual.simulate_event(ScrollEvent {
        position: row.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(SCROLL_WHEEL_UP_PX))),
        ..Default::default()
    });
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let check_after = support::bounds_of(&mut visual, PROVIDERS_CHECK_ID).expect("check at top");
    super::assert_below_header_in_screen(PROVIDERS_CHECK_ID, check_after, header, screen);
}

const DRAG_OUTSIDE_OFFSET: f32 = 80.0;

fn focus_narrow_trigger(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        let handle = view
            .settings_screen()
            .read(cx)
            .search_trigger_focus()
            .clone();
        window.focus(&handle, cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn l2_drag_off_narrow_search_trigger_does_not_drop_next_activation(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_app(cx, "l2-trigger-drag", THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    super::reopen_settings(&mut visual, window);
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());

    // Press down on trigger, drag off and release outside: overlay closes and flag clears.
    let trigger =
        support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID).expect("trigger");
    let outside = point(
        trigger.right() + px(DRAG_OUTSIDE_OFFSET),
        trigger.bottom() + px(DRAG_OUTSIDE_OFFSET),
    );
    visual.simulate_mouse_down(trigger.center(), MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());

    // Keyboard activation (Enter and Space) opens the overlay after drag-off.
    focus_narrow_trigger(&mut visual, window);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    support::press(&mut visual, "space");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());

    // Pointer press sets suppress flag, but keyboard Enter still opens without mouse-up.
    visual.simulate_mouse_down(trigger.center(), MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    focus_narrow_trigger(&mut visual, window);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    visual.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    // Next mouse click opens the overlay after another drag-off.
    visual.simulate_mouse_down(trigger.center(), MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
}

fn a11y_button_expanded(tree_json: &str, label: &str) -> Option<bool> {
    let root: serde_json::Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = root.get("nodes").and_then(serde_json::Value::as_object)?;
    nodes.values().find_map(|node| {
        if node
            .pointer("/aria/role")
            .and_then(serde_json::Value::as_str)
            == Some("Button")
            && node
                .pointer("/aria/label")
                .and_then(serde_json::Value::as_str)
                == Some(label)
        {
            node.pointer("/aria/expanded")
                .and_then(serde_json::Value::as_bool)
        } else {
            None
        }
    })
}

fn count_status_nodes(tree_json: &str, label: &str) -> usize {
    super::count_a11y_nodes(tree_json, "Status", label)
}

fn count_all_status_nodes(tree_json: &str) -> usize {
    let root: serde_json::Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let Some(nodes) = root.get("nodes").and_then(serde_json::Value::as_object) else {
        return 0;
    };
    nodes
        .values()
        .filter(|node| {
            node.pointer("/aria/role")
                .and_then(serde_json::Value::as_str)
                == Some("Status")
        })
        .count()
}

fn assert_wide_status_announcements(visual: &mut VisualTestContext) {
    resize_and_draw(visual, RESIZE_WIDE_WIDTH, THRESHOLD_HEIGHT);
    support::press(visual, "escape");
    support::draw(visual);
    assert_eq!(count_all_status_nodes(&support::a11y_tree(visual)), 0);

    type_in_search_box(visual, QUERY_CLOCK);
    let wide_one = support::a11y_tree(visual);
    assert_eq!(
        count_status_nodes(&wide_one, &search_texts::search_status_text(Some(1))),
        1
    );
    assert_eq!(count_all_status_nodes(&wide_one), 1);

    support::press(visual, "escape");
    support::draw(visual);
    assert_eq!(count_all_status_nodes(&support::a11y_tree(visual)), 0);

    type_in_search_box(visual, "zzzznoresult");
    let wide_none = support::a11y_tree(visual);
    assert_eq!(
        count_status_nodes(&wide_none, search_texts::NO_MATCH_MESSAGE),
        1
    );
    assert_eq!(count_all_status_nodes(&wide_none), 1);
}

#[gpui::test]
fn l3_narrow_trigger_aria_expanded_and_single_status_announcements(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_app(cx, "l3-a11y-status", THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    super::reopen_settings(&mut visual, window);
    let closed_tree = support::a11y_tree(&mut visual);
    assert_eq!(
        a11y_button_expanded(&closed_tree, search_texts::SEARCH_TRIGGER_LABEL),
        Some(false)
    );
    assert_eq!(count_all_status_nodes(&closed_tree), 0);

    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    let open_tree = support::a11y_tree(&mut visual);
    assert_eq!(
        a11y_button_expanded(&open_tree, search_texts::SEARCH_TRIGGER_LABEL),
        Some(true)
    );
    assert_eq!(count_all_status_nodes(&open_tree), 0);

    visual.simulate_input(QUERY_CLOCK);
    support::draw(&mut visual);
    let one_tree = support::a11y_tree(&mut visual);
    assert_eq!(
        count_status_nodes(&one_tree, &search_texts::search_status_text(Some(1))),
        1
    );
    assert_eq!(count_all_status_nodes(&one_tree), 1);

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(count_all_status_nodes(&support::a11y_tree(&mut visual)), 0);

    visual.simulate_input("zzzznoresult");
    support::draw(&mut visual);
    let empty_tree = support::a11y_tree(&mut visual);
    assert_eq!(
        count_status_nodes(&empty_tree, search_texts::NO_MATCH_MESSAGE),
        1
    );
    assert_eq!(count_all_status_nodes(&empty_tree), 1);
    assert_eq!(
        super::count_a11y_nodes(&empty_tree, "Label", search_texts::NO_MATCH_MESSAGE),
        0
    );

    assert_wide_status_announcements(&mut visual);
}

const WORK_PANEL_DOCKED_WIDTH: i32 = 1200;
const WORK_PANEL_OVERLAY_WIDTH: i32 = 950;

fn work_panel_is_open(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _, _| {
        view.current_work_panel_state().is_open()
    })
}

fn open_thread_with_work_panel(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain("t1", "p1", "Alpha")].into(),
    };
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog, cx);
    });
    support::draw(visual);
    click_selector(visual, WORK_PANEL_TOGGLE_ID);
    assert!(work_panel_is_open(visual, window));
}

#[gpui::test]
fn r2_m2_resize_with_open_work_panel_keeps_escape_on_search_and_work_panel_open(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_app(cx, "r2-m2-work-panel", WORK_PANEL_DOCKED_WIDTH, WIDE_HEIGHT);
    open_thread_with_work_panel(&mut visual, window);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_CLOCK);

    // Narrowing into work-panel overlay width registers work-panel-overlay below Settings.
    resize_and_draw(&mut visual, WORK_PANEL_OVERLAY_WIDTH, WIDE_HEIGHT);
    assert!(work_panel_is_open(&mut visual, window));
    assert_eq!(search_query(&mut visual, window), QUERY_CLOCK);

    // Escape clears search first and leaves both Settings and the work panel open.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(search_query(&mut visual, window).is_empty());
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());
    assert!(work_panel_is_open(&mut visual, window));

    // Narrowing further with search text still opens the narrow search overlay.
    type_in_search_box(&mut visual, QUERY_CLOCK);
    resize_and_draw(&mut visual, THRESHOLD_NARROW, WIDE_HEIGHT);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(search_query(&mut visual, window).is_empty());
    assert!(work_panel_is_open(&mut visual, window));
}

#[gpui::test]
fn r2_l2_narrow_search_trigger_and_nav_icons_show_sign_control_hints(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_app(cx, "r2-l2-sign-hints", THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    super::reopen_settings(&mut visual, window);

    let trigger = support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID)
        .expect("narrow trigger bounds");
    visual.simulate_mouse_move(trigger.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    visual.executor().advance_clock(HINT_HOVER_DELAY);
    visual.run_until_parked();
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| active_control_hint_text(w, cx)),
        Some(search_texts::SEARCH_TRIGGER_LABEL.to_string()),
    );

    let nav_basic = support::bounds_of(&mut visual, "settings-nav-basic")
        .expect("narrow basic nav icon bounds");
    visual.simulate_mouse_move(nav_basic.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    visual.executor().advance_clock(HINT_HOVER_DELAY);
    visual.run_until_parked();
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| active_control_hint_text(w, cx)),
        Some(settings_texts::PAGE_BASIC_TITLE.to_string()),
    );
}

const SCROLL_SHIFT_MIN_PX: f32 = 20.0;

#[gpui::test]
fn r2_l3_scrollbar_drag_blocks_pending_nav_jump_from_overwriting_offset(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_app(cx, "r2-l3-bar-drag", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_THE);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    let top_y = support::bounds_of(&mut visual, NAV_PROVIDERS_ID)
        .expect("providers nav at top")
        .origin
        .y
        .as_f32();
    let bar = support::bounds_of(&mut visual, NAV_SCROLL_BAR_ID).expect("nav scroll bar");
    let bar_bottom = point(bar.center().x, bar.bottom() - px(RIGHT_EDGE_INSET));
    visual.simulate_mouse_down(bar_bottom, MouseButton::Left, Modifiers::none());
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    let dragged_y = support::bounds_of(&mut visual, NAV_PROVIDERS_ID)
        .expect("providers nav after bar press")
        .origin
        .y
        .as_f32();
    assert!(
        dragged_y < top_y - SCROLL_SHIFT_MIN_PX,
        "bar press should scroll nav down: top_y={top_y} dragged_y={dragged_y}",
    );

    // Tab while dragging queues a nav jump to the top result, which must not move the dragged bar.
    support::press(&mut visual, "tab");
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let after_tab_y = support::bounds_of(&mut visual, NAV_PROVIDERS_ID)
        .expect("providers nav during drag")
        .origin
        .y
        .as_f32();
    assert!(
        (after_tab_y - dragged_y).abs() <= PLACE_TOLERANCE,
        "pending jump overwrote active scrollbar drag: dragged_y={dragged_y} after_tab_y={after_tab_y}",
    );
    visual.simulate_mouse_up(bar_bottom, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
}
