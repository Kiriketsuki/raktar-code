//! Integration tests for draft layout, first-send movement, empty thread placement, and chooser alignment.
//! Spec rules 10-A17-02, 10-A17-05, 10-A17-06, 10-A17-07, and 10-A20-02.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Bounds, Pixels, TestAppContext, VisualTestContext, px, size};
use raktar_app::chooser_texts;
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::control_look::install_focus_origin;
use raktar_app::draft_view::{DRAFT_COMPOSER_ID, DRAFT_HEADING_ID, DRAFT_VIEW_ID};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::Draft;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::{
    COMPOSER_ROW_GAP, COMPOSER_ROW_HEIGHT, COMPOSER_SEND_WIDTH, CONTENT_GAP,
    DRAFT_COMPOSER_LOW_OFFSET, TEXT_FIELD_MAX_HEIGHT, TOP_BAR_HEIGHT, Theme,
};
use raktar_client::{ClientError, CreateThreadInput};
use serde_json::{Value, json};
use support::composer::*;

const DRAFT_ID: &str = "draft-1";
const RUN_ID: &str = "r1";
const FIELD_ID: &str = "text-field";
const SEND_ID: &str = "composer-send";
const STOP_ID: &str = "composer-stop";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const PIXEL_TOLERANCE: f32 = 1.0;
const SETTLE_DRAWS: usize = 3;
const LOW_WINDOW_WIDTH: f32 = 900.0;
const LOW_BOUNDARY_HEIGHT: f32 = 544.0;
const BELOW_BOUNDARY_HEIGHT: f32 = 460.0;
const STANDARD_HEIGHT: f32 = 700.0;
const WIDE_WINDOW_WIDTH: f32 = 1100.0;
const TALL_WINDOW_HEIGHT: f32 = 900.0;
const EXTRA_LINE_BREAKS: usize = 12;
const CENTERED_BOTTOM_GAP_MIN: f32 = 150.0;
const PROMOTING_DROP_MIN: f32 = 100.0;
const LEFT_SPACE_MIN: f32 = 40.0;
const MIDPOINT_FACTOR: f32 = 0.5;
const DRAFT_ROW_COUNT_BELOW_FIELD: f32 = 2.0;
const FIRST_SEND_TEXT: &str = "first message";
const DRAFT_TEXT: &str = "hello";
const STEER_TEXT: &str = "steer text";
const REFUSED_ERROR: &str = "refused";
const EMPTY_THREAD_POSITION: u64 = 1;
const RUN_STARTED_AT: &str = "2026-12-23T18:00:00Z";

#[derive(Default)]
struct RecordingCreateCall {
    calls: Mutex<Vec<(String, CreateThreadInput)>>,
}

impl RecordingCreateCall {
    fn calls(&self) -> Vec<(String, CreateThreadInput)> {
        self.calls.lock().expect("create calls lock").clone()
    }
}

impl CreateThreadCall for RecordingCreateCall {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        self.calls
            .lock()
            .expect("create calls lock")
            .push((command_id, input));
    }
}

fn bounds_top(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32()
}

fn bounds_bottom(bounds: Bounds<Pixels>) -> f32 {
    bounds.origin.y.as_f32() + bounds.size.height.as_f32()
}

fn bounds_left(bounds: Bounds<Pixels>) -> f32 {
    bounds.left().as_f32()
}

fn bounds_right(bounds: Bounds<Pixels>) -> f32 {
    bounds.right().as_f32()
}

fn bounds_center_y(bounds: Bounds<Pixels>) -> f32 {
    bounds.center().y.as_f32()
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..SETTLE_DRAWS {
        support::draw(visual);
    }
}

fn resize_and_settle(visual: &mut VisualTestContext, width: f32, height: f32) {
    visual.simulate_resize(size(px(width), px(height)));
    draw_settled(visual);
}

fn assert_approx(label: &str, measured: f32, expected: f32) {
    let diff = (measured - expected).abs();
    assert!(
        diff <= PIXEL_TOLERANCE,
        "{label}: measured={measured}, expected={expected}, diff={diff}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn require_bounds(visual: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"))
}

fn seeded_draft(text: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn ready_local_env() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local",
        "status": "ready",
        "found": true,
        "version": null,
        "sign_in_status": "unknown",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [
            {"id": "m1", "name": "First", "default_flag": true},
            {"id": "m2", "name": "Second", "default_flag": false}
        ],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn install_theme(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
}

fn open_draft(
    cx: &mut TestAppContext,
    name: &str,
    text: &str,
    width: f32,
    height: f32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    install_theme(cx);
    let draft = seeded_draft(text);
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map = BTreeMap::from([(DRAFT_ID.to_string(), draft)]);
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save drafts");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
        view.apply_shell_event(
            ShellEvent::Environment(ready_local_env()),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(&mut visual);
    resize_and_settle(&mut visual, width, height);
    (dir, window, visual)
}

fn open_thread_with_projection(
    cx: &mut TestAppContext,
    name: &str,
    catalog: raktar_app::catalog_data::CatalogData,
    projection: Value,
    width: f32,
    height: f32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    install_theme(cx);
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.apply_shell_event(
            ShellEvent::Environment(ready_local_env()),
            Duration::ZERO,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, projection)), cx);
    });
    support::activate(&mut visual);
    resize_and_settle(&mut visual, width, height);
    (dir, window, visual)
}

fn wait_for_create_call(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
) -> String {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        !call_for_wait.calls().is_empty()
    });
    assert!(ready, "first send create call did not arrive");
    call.calls()[0].0.clone()
}

fn route_of(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _window, _cx| view.route().clone())
}

fn assert_low_draft_place(
    visual: &mut VisualTestContext,
    window_height: f32,
    label: &str,
) -> Bounds<Pixels> {
    let draft_view = require_bounds(visual, DRAFT_VIEW_ID);
    let composer = require_bounds(visual, DRAFT_COMPOSER_ID);
    let heading = require_bounds(visual, DRAFT_HEADING_ID);
    let expected_top_offset = (window_height - TOP_BAR_HEIGHT) - DRAFT_COMPOSER_LOW_OFFSET;
    assert_approx(
        &format!("{label} composer top offset"),
        bounds_top(composer) - bounds_top(draft_view),
        expected_top_offset,
    );
    assert_approx(
        &format!("{label} composer offset from area bottom"),
        bounds_bottom(draft_view) - bounds_top(composer),
        DRAFT_COMPOSER_LOW_OFFSET,
    );
    assert_approx(
        &format!("{label} heading gap above composer"),
        bounds_top(composer) - bounds_bottom(heading),
        CONTENT_GAP,
    );
    assert!(
        bounds_top(heading) >= bounds_top(draft_view) - PIXEL_TOLERANCE,
        "{label} heading escaped top edge: measured_top={}, area_top={}, tolerance={PIXEL_TOLERANCE}",
        bounds_top(heading),
        bounds_top(draft_view)
    );
    composer
}

fn assert_promoting_place(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    before_composer: Bounds<Pixels>,
) {
    assert_eq!(
        route_of(visual, window),
        Route::Draft {
            draft_id: DRAFT_ID.to_string()
        }
    );
    assert!(
        visual.debug_bounds(DRAFT_HEADING_ID).is_none(),
        "draft heading must disappear during first send"
    );
    let promoting_draft = require_bounds(visual, DRAFT_VIEW_ID);
    let promoting_composer = require_bounds(visual, DRAFT_COMPOSER_ID);
    let mode = require_bounds(visual, chooser_texts::MODE_CONTROL_ID);
    let rows_below = DRAFT_ROW_COUNT_BELOW_FIELD * (CONTENT_GAP + COMPOSER_ROW_HEIGHT);
    assert_approx(
        "promoting mode bottom matches draft bottom",
        bounds_bottom(mode),
        bounds_bottom(promoting_draft),
    );
    assert_approx(
        "promoting composer bottom plus rows matches draft bottom",
        bounds_bottom(promoting_composer) + rows_below,
        bounds_bottom(promoting_draft),
    );
    assert!(
        bounds_top(promoting_composer) > bounds_top(before_composer) + PROMOTING_DROP_MIN,
        "promoting composer did not drop to bottom: measured_top={}, before_top={}, min_drop={PROMOTING_DROP_MIN}",
        bounds_top(promoting_composer),
        bounds_top(before_composer)
    );
}

fn assert_restored_draft_place(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    before_composer: Bounds<Pixels>,
    before_heading: Bounds<Pixels>,
) {
    assert_eq!(
        route_of(visual, window),
        Route::Draft {
            draft_id: DRAFT_ID.to_string()
        }
    );
    let after_composer = require_bounds(visual, DRAFT_COMPOSER_ID);
    let after_heading = require_bounds(visual, DRAFT_HEADING_ID);
    assert_approx(
        "restored composer top matches original",
        bounds_top(after_composer),
        bounds_top(before_composer),
    );
    assert_approx(
        "restored heading top matches original",
        bounds_top(after_heading),
        bounds_top(before_heading),
    );
    assert_approx(
        "restored heading bottom matches original",
        bounds_bottom(after_heading),
        bounds_bottom(before_heading),
    );
    assert_approx(
        "restored heading gap above composer",
        bounds_top(after_composer) - bounds_bottom(after_heading),
        CONTENT_GAP,
    );
    assert_eq!(
        composer_text(visual, window).as_deref(),
        Some(FIRST_SEND_TEXT)
    );
}

fn assert_empty_thread_bottom(visual: &mut VisualTestContext, window_height: f32, label: &str) {
    assert!(
        visual.debug_bounds(DRAFT_VIEW_ID).is_none(),
        "{label} must not show draft view"
    );
    let field = require_bounds(visual, FIELD_ID);
    let send = require_bounds(visual, SEND_ID);
    assert_approx(
        &format!("{label} bottom spacer below send"),
        window_height - bounds_bottom(send),
        CONTENT_GAP,
    );
    assert_approx(
        &format!("{label} gap between field and send"),
        bounds_top(send) - bounds_bottom(field),
        CONTENT_GAP,
    );
    let midpoint = TOP_BAR_HEIGHT + (window_height - TOP_BAR_HEIGHT) * MIDPOINT_FACTOR;
    assert!(
        bounds_top(field) > midpoint,
        "{label} field top below midpoint: measured_top={}, expected_gt={midpoint}",
        bounds_top(field)
    );
}

fn assert_chooser_before_send(visual: &mut VisualTestContext, field_id: &'static str, label: &str) {
    let field = require_bounds(visual, field_id);
    let chooser = require_bounds(visual, chooser_texts::CHOOSER_CONTROL_ID);
    let send = require_bounds(visual, SEND_ID);
    assert!(
        bounds_left(chooser) > bounds_left(field) + LEFT_SPACE_MIN,
        "{label} chooser left space: measured_left={}, field_left={}, min_space={LEFT_SPACE_MIN}",
        bounds_left(chooser),
        bounds_left(field)
    );
    assert_approx(
        &format!("{label} send right matches field right"),
        bounds_right(send),
        bounds_right(field),
    );
    assert_approx(
        &format!("{label} gap between chooser and send"),
        bounds_left(send) - bounds_right(chooser),
        COMPOSER_ROW_GAP,
    );
    assert_approx(
        &format!("{label} chooser and send share vertical center"),
        bounds_center_y(chooser),
        bounds_center_y(send),
    );
    assert!(
        bounds_bottom(field) <= bounds_top(send) + PIXEL_TOLERANCE,
        "{label} row below field: field_bottom={}, send_top={}, tolerance={PIXEL_TOLERANCE}",
        bounds_bottom(field),
        bounds_top(send)
    );
}

fn assert_thread_chooser_before_stop(visual: &mut VisualTestContext) {
    let field = require_bounds(visual, FIELD_ID);
    let chooser = require_bounds(visual, chooser_texts::CHOOSER_CONTROL_ID);
    let stop = require_bounds(visual, STOP_ID);
    assert!(
        bounds_left(chooser) > bounds_left(field) + LEFT_SPACE_MIN,
        "thread stop chooser left space: measured_left={}, field_left={}, min_space={LEFT_SPACE_MIN}",
        bounds_left(chooser),
        bounds_left(field)
    );
    assert_approx(
        "thread stop right matches field right",
        bounds_right(stop),
        bounds_right(field),
    );
    assert_approx(
        "thread chooser right sits before stop slot",
        bounds_right(field) - COMPOSER_SEND_WIDTH - bounds_right(chooser),
        COMPOSER_ROW_GAP,
    );
    assert!(
        bounds_right(chooser) <= bounds_left(stop) + PIXEL_TOLERANCE,
        "thread chooser left of stop: chooser_right={}, stop_left={}, tolerance={PIXEL_TOLERANCE}",
        bounds_right(chooser),
        bounds_left(stop)
    );
    assert_approx(
        "thread chooser and stop share vertical center",
        bounds_center_y(chooser),
        bounds_center_y(stop),
    );
}

// 10-A17-02 (B71, A17): low windows lower the draft composer and keep the heading above it.
#[gpui::test]
fn b71_a17_low_window_keeps_heading_directly_above_lower_draft_composer(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) =
        open_draft(cx, "b71-low", "", LOW_WINDOW_WIDTH, LOW_BOUNDARY_HEIGHT);
    assert_low_draft_place(&mut visual, LOW_BOUNDARY_HEIGHT, "at-544");

    resize_and_settle(&mut visual, LOW_WINDOW_WIDTH, BELOW_BOUNDARY_HEIGHT);
    let short_composer = assert_low_draft_place(&mut visual, BELOW_BOUNDARY_HEIGHT, "at-460");

    for _ in 0..EXTRA_LINE_BREAKS {
        support::press(&mut visual, "shift-enter");
    }
    draw_settled(&mut visual);
    let draft_view = require_bounds(&mut visual, DRAFT_VIEW_ID);
    let grown_composer = require_bounds(&mut visual, DRAFT_COMPOSER_ID);
    let grown_heading = require_bounds(&mut visual, DRAFT_HEADING_ID);
    assert_approx(
        "grown composer caps at max height",
        grown_composer.size.height.as_f32(),
        TEXT_FIELD_MAX_HEIGHT,
    );
    assert!(
        bounds_top(grown_composer) < bounds_top(short_composer) - PIXEL_TOLERANCE,
        "grown composer must shift upward: measured_top={}, before_top={}",
        bounds_top(grown_composer),
        bounds_top(short_composer)
    );
    assert_approx(
        "grown heading gap above composer",
        bounds_top(grown_composer) - bounds_bottom(grown_heading),
        CONTENT_GAP,
    );
    assert!(
        bounds_top(grown_heading) >= bounds_top(draft_view) - PIXEL_TOLERANCE,
        "grown heading escaped top edge: measured_top={}, area_top={}, tolerance={PIXEL_TOLERANCE}",
        bounds_top(grown_heading),
        bounds_top(draft_view)
    );
}

// 10-A17-05 and 10-A17-06 (B73, B74, A17): first send drops composer and failure restores place.
#[gpui::test]
fn b73_b74_a17_first_send_moves_composer_to_bottom_and_failure_restores_place(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_draft(
        cx,
        "b73-b74-promote",
        FIRST_SEND_TEXT,
        LOW_WINDOW_WIDTH,
        STANDARD_HEIGHT,
    );
    let call = Arc::new(RecordingCreateCall::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    let before_draft = require_bounds(&mut visual, DRAFT_VIEW_ID);
    let before_composer = require_bounds(&mut visual, DRAFT_COMPOSER_ID);
    let before_heading = require_bounds(&mut visual, DRAFT_HEADING_ID);
    assert!(
        bounds_bottom(before_draft) - bounds_bottom(before_composer) > CENTERED_BOTTOM_GAP_MIN,
        "draft composer must start centered: bottom_gap={}, min_gap={CENTERED_BOTTOM_GAP_MIN}",
        bounds_bottom(before_draft) - bounds_bottom(before_composer)
    );

    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let command_id = wait_for_create_call(&mut visual, window, &call);
    draw_settled(&mut visual);
    assert_promoting_place(&mut visual, window, before_composer);

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Err(ClientError::runtime(REFUSED_ERROR)), cx);
    });
    draw_settled(&mut visual);
    assert_restored_draft_place(&mut visual, window, before_composer, before_heading);
}

// 10-A17-07 (B75, A17): an empty thread anchors its composer at the bottom of the area.
#[gpui::test]
fn b75_a17_empty_thread_places_composer_at_bottom(cx: &mut TestAppContext) {
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "unrestricted"
        },
        "runs": [],
        "items": [],
        "position": EMPTY_THREAD_POSITION
    });
    let (_dir, _window, mut visual) = open_thread_with_projection(
        cx,
        "b75-empty-thread",
        live_catalog(&[THREAD_ID]),
        projection,
        WIDE_WINDOW_WIDTH,
        STANDARD_HEIGHT,
    );
    assert_empty_thread_bottom(&mut visual, STANDARD_HEIGHT, "at-700");

    resize_and_settle(&mut visual, WIDE_WINDOW_WIDTH, TALL_WINDOW_HEIGHT);
    assert_empty_thread_bottom(&mut visual, TALL_WINDOW_HEIGHT, "at-900");
}

// 10-A20-02 (B78, A20): draft chooser sits right-aligned directly before Send.
#[gpui::test]
fn b78_a20_draft_chooser_right_aligned_before_send(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_draft(
        cx,
        "b78-draft-chooser",
        DRAFT_TEXT,
        WIDE_WINDOW_WIDTH,
        STANDARD_HEIGHT,
    );
    assert_chooser_before_send(&mut visual, DRAFT_COMPOSER_ID, "draft");
}

// 10-A20-02 (B78, A20): thread chooser sits right-aligned directly before Stop and Send.
#[gpui::test]
fn b78_a20_thread_chooser_right_aligned_before_send_and_stop(cx: &mut TestAppContext) {
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": "unrestricted"
        },
        "runs": [{
            "run_id": RUN_ID,
            "status": "running",
            "started_at": RUN_STARTED_AT
        }],
        "items": [],
        "position": EMPTY_THREAD_POSITION
    });
    let (_dir, window, mut visual) = open_thread_with_projection(
        cx,
        "b78-thread-chooser",
        support::stop::catalog(RUN_ID, "running"),
        projection,
        WIDE_WINDOW_WIDTH,
        STANDARD_HEIGHT,
    );
    assert_thread_chooser_before_stop(&mut visual);

    set_composer_text(&mut visual, window, STEER_TEXT);
    draw_settled(&mut visual);
    assert_chooser_before_send(&mut visual, FIELD_ID, "thread-send");
}
