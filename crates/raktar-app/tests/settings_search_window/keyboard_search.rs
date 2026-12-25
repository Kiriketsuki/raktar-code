//! GPUI window tests for keyboard bindings search, recording cancel and shortcut blocking.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, KeyDownEvent, Keystroke, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use raktar_app::binding_dispatch::default_binding_rules;
use raktar_app::catalog_data::{ProjectRow, ThreadRow};
use raktar_app::control_look::window_focus_origin;
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::environment_bindings::{
    KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION, SIDEBAR_SHOW_HIDE_ACTION,
};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::keyboard_bindings_page::{
    KEYBOARD_BINDINGS_PAGE_ID, ROW_NEW_THREAD_ID, binding_record_id, binding_row_id,
};
use raktar_app::keyboard_bindings_texts as kb_texts;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_search_texts as search_texts;
use raktar_app::settings_texts;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::theme::LIGHT_PALETTE;
use raktar_client::ConnectionState;
use serde_json::json;

use super::{
    FRAME_DRAW_LIMIT, HEADER_ID, SCREEN_ID, SHORT_WIDTH, THRESHOLD_HEIGHT, THRESHOLD_NARROW,
    WIDE_HEIGHT, WIDE_WIDTH, assert_below_header_in_screen, click_selector, has_focus_mark_quad,
    open_app, open_settings, resize_and_draw, search_field_focused, search_query, support,
    type_in_search_box, with_main_view,
};

const SHORT_KB_HEIGHT: i32 = 340;
const SCROLL_WHEEL_DOWN_PX: f32 = -900.0;
const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const QUERY_KB_DESCRIPTION: &str = "creating a new thread";
const QUERY_NEW_THREAD: &str = kb_texts::SECTION_NEW_THREAD;
const EXTRA_CHORDS: [&str; 4] = ["primary+1", "primary+2", "primary+3", "primary+4"];

fn primary_b() -> &'static str {
    match Platform::current() {
        Platform::MacOs => "cmd-b",
        _ => "ctrl-b",
    }
}

fn live_keyboard_env(rules: Vec<KeyboardBindingRule>) -> EnvironmentViewData {
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
            "display_name": "Workstation"
        })),
        server_settings: Arc::new(json!({ "display_name": "Workstation" })),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: rules,
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    }))
}

fn connect_with_bindings(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    rules: Vec<KeyboardBindingRule>,
) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some("env-1".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    let catalog = CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]),
        threads: Arc::new(Vec::new()),
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
        view.apply_environment_data(live_keyboard_env(rules), cx);
        view.apply_catalog_data(catalog, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn is_recording(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, _window, cx| {
        view.settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .read(cx)
            .is_recording()
    })
}

fn first_row_record_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        let page = view
            .settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .clone();
        page.read(cx)
            .tab_stops()
            .first()
            .is_some_and(|handle| handle.is_focused(window))
    })
}

fn many_new_thread_rules() -> Vec<KeyboardBindingRule> {
    let mut rules = default_binding_rules();
    for chord in EXTRA_CHORDS {
        rules.push(KeyboardBindingRule {
            action: NEW_THREAD_ACTION.to_string(),
            chord: chord.to_string(),
            condition: None,
        });
    }
    rules
}

#[gpui::test]
fn b5_b6_a2_search_finds_keyboard_bindings_page_and_jumps_to_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "kb-search", SHORT_WIDTH, SHORT_KB_HEIGHT);
    connect_with_bindings(&mut visual, window, many_new_thread_rules());
    open_settings(&mut visual);
    let result_id = search_texts::result_element_id(ROW_NEW_THREAD_ID);

    type_in_search_box(&mut visual, settings_texts::PAGE_KEYBOARD_TITLE);
    assert!(support::bounds_of(&mut visual, &result_id).is_some());
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(&mut visual, KEYBOARD_BINDINGS_PAGE_ID).is_some());
    assert!(first_row_record_focused(&mut visual, window));
    assert!(support::bounds_of(&mut visual, &binding_row_id(1)).is_some());

    // Scroll down past the first row, then jump back to the first row via description search.
    let page = support::bounds_of(&mut visual, KEYBOARD_BINDINGS_PAGE_ID).expect("kb page");
    visual.simulate_event(ScrollEvent {
        position: page.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(SCROLL_WHEEL_DOWN_PX))),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);

    type_in_search_box(&mut visual, QUERY_KB_DESCRIPTION);
    support::press(&mut visual, "enter");
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(first_row_record_focused(&mut visual, window));
    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Keyboard
    );
    assert!(has_focus_mark_quad(
        &mut visual,
        &binding_record_id(0),
        LIGHT_PALETTE
    ));
    let header = support::bounds_of(&mut visual, HEADER_ID).expect("header");
    let screen = support::bounds_of(&mut visual, SCREEN_ID).expect("screen");
    let row0 = support::bounds_of(&mut visual, &binding_row_id(0)).expect("row 0");
    assert_below_header_in_screen("keyboard-binding-row-0", row0, header, screen);
}

fn assert_narrow_trigger_ends_recording(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    resize_and_draw(visual, THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    support::press(visual, "escape");
    support::draw(visual);
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    click_selector(visual, &binding_record_id(0));
    assert!(is_recording(visual, window));
    click_selector(visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(!is_recording(visual, window));
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
}

#[gpui::test]
fn b31_b5_recording_ends_on_search_click_and_recorded_keys_never_land_in_search(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_app(cx, "kb-rec-search", WIDE_WIDTH, WIDE_HEIGHT);
    connect_with_bindings(&mut visual, window, default_binding_rules());
    open_settings(&mut visual);
    let result_id = search_texts::result_element_id(ROW_NEW_THREAD_ID);

    type_in_search_box(&mut visual, QUERY_NEW_THREAD);
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);

    // Recorded key goes to the binding row and never lands in the search field.
    click_selector(&mut visual, &binding_record_id(0));
    assert!(is_recording(&mut visual, window));
    support::press(&mut visual, "a");
    support::draw(&mut visual);
    assert!(!is_recording(&mut visual, window));
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);

    // Escape ends recording without clearing the search query or closing Settings.
    click_selector(&mut visual, &binding_record_id(0));
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(!is_recording(&mut visual, window));
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());

    // Clicking search box or search result ends recording under the rules of main.
    click_selector(&mut visual, &binding_record_id(0));
    click_selector(&mut visual, search_texts::SEARCH_BOX_ID);
    assert!(!is_recording(&mut visual, window));
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);

    click_selector(&mut visual, &binding_record_id(0));
    click_selector(&mut visual, &result_id);
    assert!(!is_recording(&mut visual, window));
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());

    assert_narrow_trigger_ends_recording(&mut visual, window);
}

fn plain_and_command_rules() -> Vec<KeyboardBindingRule> {
    vec![
        KeyboardBindingRule {
            action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
            chord: "k".to_string(),
            condition: None,
        },
        KeyboardBindingRule {
            action: SIDEBAR_SHOW_HIDE_ACTION.to_string(),
            chord: "primary+b".to_string(),
            condition: None,
        },
        KeyboardBindingRule {
            action: NEW_THREAD_ACTION.to_string(),
            chord: "n".to_string(),
            condition: None,
        },
    ]
}

fn assert_command_sidebar_toggle_with_query(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    expected_query: &str,
) {
    // Command chord with prefer_character_input yields because shortcut_may_run sees text focus.
    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(primary_b()).expect("primary+b"),
        is_held: false,
        prefer_character_input: true,
    });
    support::draw(visual);
    assert!(support::bounds_of(visual, SIDEBAR_PANEL_ID).is_some());

    // Normal command-modifier sidebar toggle still works behind Settings (B222) with query text.
    support::press(visual, primary_b());
    support::draw(visual);
    assert!(support::bounds_of(visual, SIDEBAR_PANEL_ID).is_none());
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
    assert_eq!(search_query(visual, window), expected_query);

    support::press(visual, primary_b());
    support::draw(visual);
    assert!(support::bounds_of(visual, SIDEBAR_PANEL_ID).is_some());
}

fn connect_on_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    rules: Vec<KeyboardBindingRule>,
) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some(ENV_ID.to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    let catalog = CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]),
        threads: Arc::new(vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "One")]),
    };
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
        view.apply_environment_data(live_keyboard_env(rules), cx);
        view.apply_catalog_data(catalog, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn route_and_draft_state(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) -> (Route, Vec<Route>, u64) {
    with_main_view(visual, window, |view, _, _| {
        (
            view.route().clone(),
            view.route_history()
                .entries()
                .into_iter()
                .cloned()
                .collect(),
            view.draft_rows_revision(),
        )
    })
}

fn assert_plain_n_blocked_on_draft_route(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    support::press(visual, "escape");
    support::draw(visual);
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, SCREEN_ID).is_none());

    with_main_view(visual, window, |view, window, cx| {
        view.open_route(Route::Home, window, cx);
    });
    support::draw(visual);
    let state_before = route_and_draft_state(visual, window);
    assert!(
        matches!(state_before.0, Route::Draft { .. }),
        "expected home draft route, got {:?}",
        state_before.0
    );

    open_settings(visual);
    click_selector(visual, search_texts::SEARCH_BOX_ID);
    assert!(search_field_focused(visual, window));
    support::press(visual, "n");
    visual.simulate_input("n");
    support::draw(visual);

    assert_eq!(route_and_draft_state(visual, window), state_before);
    assert_eq!(search_query(visual, window), "n");
}

#[gpui::test]
fn b5_b222_plain_key_shortcut_blocked_when_search_focused_while_command_sidebar_works(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_app(cx, "kb-plain-search", WIDE_WIDTH, WIDE_HEIGHT);
    connect_on_thread(&mut visual, window, plain_and_command_rules());
    let thread_route = Route::Thread {
        environment_id: ENV_ID.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    let state_before = route_and_draft_state(&mut visual, window);
    assert_eq!(state_before.0, thread_route);

    open_settings(&mut visual);
    click_selector(&mut visual, search_texts::SEARCH_BOX_ID);
    assert!(search_field_focused(&mut visual, window));
    assert!(support::bounds_of(&mut visual, SIDEBAR_PANEL_ID).is_some());

    // Plain-key shortcuts never fire while the search field has focus.
    support::press(&mut visual, "k");
    visual.simulate_input("k");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, SIDEBAR_PANEL_ID).is_some());
    assert_eq!(search_query(&mut visual, window), "k");

    support::press(&mut visual, "n");
    visual.simulate_input("n");
    support::draw(&mut visual);
    assert_eq!(route_and_draft_state(&mut visual, window), state_before);
    assert_eq!(search_query(&mut visual, window), "kn");

    assert_command_sidebar_toggle_with_query(&mut visual, window, "kn");
    assert_plain_n_blocked_on_draft_route(&mut visual, window);
}

#[gpui::test]
fn r2_m1_resize_narrow_while_recording_keeps_overlay_closed_and_text_kept(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "kb-resize-record", WIDE_WIDTH, WIDE_HEIGHT);
    connect_with_bindings(&mut visual, window, default_binding_rules());
    open_settings(&mut visual);

    type_in_search_box(&mut visual, QUERY_NEW_THREAD);
    let result_id = search_texts::result_element_id(ROW_NEW_THREAD_ID);
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(&mut visual, KEYBOARD_BINDINGS_PAGE_ID).is_some());

    click_selector(&mut visual, &binding_record_id(0));
    assert!(is_recording(&mut visual, window));

    resize_and_draw(&mut visual, THRESHOLD_NARROW, WIDE_HEIGHT);
    assert!(is_recording(&mut visual, window));
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);

    // Escape stops recording first while Settings and the kept search text stay intact.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(!is_recording(&mut visual, window));
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);

    // Clicking the narrow trigger later opens the overlay with the kept search text.
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    assert_eq!(search_query(&mut visual, window), QUERY_NEW_THREAD);
    assert!(support::bounds_of(&mut visual, &result_id).is_some());
}
