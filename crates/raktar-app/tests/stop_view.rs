mod support;

use support::composer::*;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::environment_bindings::STOP_WORK_ACTION;
use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentViewData,
};
use raktar_app::route_view::ThreadData;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_host::StopCall;
use raktar_app::stop_texts;
use raktar_app::work_panel_view::WORK_PANEL_PANEL_ID;
use raktar_client::{
    CatalogPhase, ClientError, EmergencyStopInput, EmergencyStopOutcome, EmergencyStopReply,
    MessageDelivery, StopThreadInput, ThreadPhase,
};
use raktar_wire::EnvironmentSnapshot;
use serde_json::{Value, json};

const RUN_ID: &str = "r1";

#[derive(Default)]
struct RecordingStopCall {
    stops: Mutex<Vec<(String, StopThreadInput)>>,
    emergencies: Mutex<Vec<(String, EmergencyStopInput)>>,
}

impl RecordingStopCall {
    fn stops(&self) -> Vec<(String, StopThreadInput)> {
        self.stops.lock().expect("stops lock").clone()
    }

    fn emergencies(&self) -> Vec<(String, EmergencyStopInput)> {
        self.emergencies.lock().expect("emergencies lock").clone()
    }
}

impl StopCall for RecordingStopCall {
    fn start_stop(&self, command_id: String, input: StopThreadInput) {
        self.stops
            .lock()
            .expect("stops lock")
            .push((command_id, input));
    }

    fn start_emergency_stop(&self, command_id: String, input: EmergencyStopInput) {
        self.emergencies
            .lock()
            .expect("emergencies lock")
            .push((command_id, input));
    }
}

fn catalog(run_id: &str, status: &str) -> CatalogData {
    let mut first = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    first.presented_run = Some(PresentedRunRow {
        run_id: run_id.to_string(),
        status: status.to_string(),
        ..PresentedRunRow::default()
    });
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![
            first,
            ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other"),
        ]
        .into(),
    }
}

fn failed_threads_catalog() -> CatalogData {
    let mut first = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    first.presented_run = Some(PresentedRunRow {
        run_id: RUN_ID.to_string(),
        status: "failed".to_string(),
        ..PresentedRunRow::default()
    });
    let mut second = ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other");
    second.presented_run = Some(PresentedRunRow {
        run_id: RUN_ID.to_string(),
        status: "failed".to_string(),
        ..PresentedRunRow::default()
    });
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![first, second].into(),
    }
}

fn projection(run_id: &str, status: &str, items: Vec<Value>) -> Value {
    run_projection(run_id, status, None, false, items)
}

fn run_projection(
    run_id: &str,
    status: &str,
    stop_requested_at: Option<&str>,
    on_hold: bool,
    items: Vec<Value>,
) -> Value {
    let mut run = json!({
        "run_id": run_id,
        "thread_id": THREAD_ID,
        "ordinal": 1,
        "user_message_id": "u1",
        "status": status,
        "provider": "fake",
        "model": "model",
        "requested_at": "2026-12-23T18:00:00Z",
        "started_at": null,
        "completed_at": null,
        "on_hold": on_hold
    });
    if let Some(stop) = stop_requested_at {
        run["stop_requested_at"] = json!(stop);
    }
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan", "status": status},
        "runs": [run],
        "pending_requests": [],
        "items": items
    })
}

fn thread_data(thread_id: &str, revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        thread_id: thread_id.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, catalog: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    support::draw(visual);
}

fn apply_projection(visual: &mut VisualTestContext, window: AnyWindowHandle, projection: Value) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, 2, projection)), cx);
    });
    support::draw(visual);
}

fn apply_catalog_now(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
}

fn apply_projection_now(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    projection: Value,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, 3, projection)), cx);
    });
}

fn apply_status(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    status: &str,
    items: Vec<Value>,
) {
    apply_catalog(visual, window, catalog(RUN_ID, status));
    apply_projection(visual, window, projection(RUN_ID, status, items));
}

fn open_running_thread(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingStopCall>,
) {
    open_running_thread_with_items(cx, name, Vec::new())
}

fn open_running_thread_with_items(
    cx: &mut TestAppContext,
    name: &str,
    items: Vec<Value>,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingStopCall>,
) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    apply_projection(&mut visual, window, projection(RUN_ID, "running", items));
    support::activate(&mut visual);
    support::draw(&mut visual);
    let calls = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_stop_call(calls.clone());
    });
    (dir, window, visual, calls)
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        support::draw(visual);
    }
}

fn scroll_to_middle(visual: &mut VisualTestContext) {
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    draw_settled(visual);
}

fn click_selector_with_count(visual: &mut VisualTestContext, selector: &'static str, count: usize) {
    let position = visual
        .debug_bounds(selector)
        .expect("control bounds")
        .center();
    visual.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    support::draw(visual);
}

fn advance_stop_clock(visual: &mut VisualTestContext, seconds: u64) {
    visual
        .executor()
        .advance_clock(Duration::from_secs(seconds));
    visual.run_until_parked();
    support::draw(visual);
    visual.run_until_parked();
    support::draw(visual);
}

fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        if let Some(composer) = view.composer_view() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    });
    support::draw(visual);
}

fn open_route_only(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    support::draw(visual);
}

const LONG_ROW_SELECTORS: [&str; 20] = [
    "timeline-row-m1",
    "timeline-row-m2",
    "timeline-row-m3",
    "timeline-row-m4",
    "timeline-row-m5",
    "timeline-row-m6",
    "timeline-row-m7",
    "timeline-row-m8",
    "timeline-row-m9",
    "timeline-row-m10",
    "timeline-row-m11",
    "timeline-row-m12",
    "timeline-row-m13",
    "timeline-row-m14",
    "timeline-row-m15",
    "timeline-row-m16",
    "timeline-row-m17",
    "timeline-row-m18",
    "timeline-row-m19",
    "timeline-row-m20",
];

fn long_items() -> Vec<Value> {
    (1..=LONG_ROW_SELECTORS.len())
        .map(|ordinal| {
            json!({
                "item_id": format!("m{ordinal}"),
                "thread_id": THREAD_ID,
                "run_id": RUN_ID,
                "ordinal": ordinal,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "user",
                    "maker": "user",
                    "text": format!("row {ordinal}"),
                    "created_at": "2026-12-23T18:00:00Z"
                },
                "updated_at": "2026-12-23T18:00:00Z"
            })
        })
        .collect()
}

fn failure_projection() -> Value {
    let mut items = long_items();
    items.push(json!({
        "item_id": "error-1", "thread_id": THREAD_ID, "run_id": RUN_ID,
        "ordinal": 21, "type": "error", "status": "failed",
        "body": {"tag": "transport-closed", "message": "the connection closed"},
        "updated_at": "2026-12-23T18:00:00Z"
    }));
    projection(RUN_ID, "failed", items)
}

fn first_visible_row(visual: &mut VisualTestContext) -> (&'static str, Bounds<Pixels>) {
    let rows: Vec<(&'static str, Bounds<Pixels>)> = LONG_ROW_SELECTORS
        .iter()
        .filter_map(|selector| {
            visual
                .debug_bounds(selector)
                .map(|bounds| (*selector, bounds))
        })
        .filter(|(_, bounds)| {
            bounds.origin.y.as_f32() + bounds.size.height.as_f32() > 40.0
                && bounds.origin.y.as_f32() < 500.0
        })
        .collect();
    rows.into_iter()
        .min_by(|(_, left), (_, right)| left.origin.y.as_f32().total_cmp(&right.origin.y.as_f32()))
        .expect("visible row")
}

#[gpui::test]
fn a14_a6_stop_line_emergency_stop_and_run_end(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-line");
    assert!(visual.debug_bounds("composer-stop").is_some());
    assert!(visual.debug_bounds("composer-send").is_none());
    click_selector(&mut visual, "composer-stop");
    let stops = calls.stops();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].1.thread_id, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_some());
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_none());
    assert!(with_main_view(&mut visual, window, |view, _window, _cx| {
        view.stop_timer_running()
    }));
    advance_stop_clock(&mut visual, 10);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The agent did not answer Stop"));
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
    click_selector(&mut visual, "stop-line-emergency-stop");
    let emergencies = calls.emergencies();
    assert_eq!(emergencies.len(), 1);
    assert_eq!(emergencies[0].1.thread_id, THREAD_ID);
    assert_eq!(emergencies[0].1.run_id.as_deref(), Some(RUN_ID));
    let (command_id, input) = emergencies[0].clone();
    let reply = EmergencyStopReply {
        cursor: 1,
        outcome: EmergencyStopOutcome::Released,
        shared_thread_ids: Vec::new(),
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result: Ok(reply),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(stop_texts::EMERGENCY_RELEASED_TEXT));
    apply_status(&mut visual, window, "interrupted", Vec::new());
    support::draw(&mut visual);
    assert!(visual.debug_bounds("stop-line").is_none());
    assert!(!with_main_view(
        &mut visual,
        window,
        |view, _window, _cx| { view.stop_timer_running() }
    ));
}

#[gpui::test]
fn a17_b20_second_stop_after_ten_seconds_sends_new_command(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, calls) = open_running_thread(cx, "second-stop");
    click_selector(&mut visual, "composer-stop");
    let first = calls.stops();
    assert_eq!(first.len(), 1);
    advance_stop_clock(&mut visual, 10);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    let stops = calls.stops();
    assert_eq!(stops.len(), 2);
    assert_ne!(stops[0].0, stops[1].0);
    assert_eq!(stops[1].1.thread_id, THREAD_ID);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Stopping the run"));
    advance_stop_clock(&mut visual, 10);
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
}

#[gpui::test]
fn a7_b26_b27_composer_stop_yields_to_send_and_send_never_stops(cx: &mut TestAppContext) {
    let (dir, window, mut visual, calls) = open_running_thread(cx, "composer-stop");
    let send = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send.clone());
    });
    assert!(visual.debug_bounds("composer-stop").is_some());
    focus_composer(&mut visual, window);
    visual.simulate_input("draft");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("composer-send").is_some());
    assert!(visual.debug_bounds("composer-stop").is_none());
    click_selector(&mut visual, "composer-send");
    assert!(calls.stops().is_empty());
    let requests = wait_send_calls(&mut visual, window, &send, 1);
    assert_eq!(requests[0].1.delivery, MessageDelivery::Steer);
    set_composer_text(&mut visual, window, "");
    assert!(visual.debug_bounds("composer-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn b20_failed_stop_shows_notice_and_ends_pending_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "failed-stop");
    click_selector(&mut visual, "composer-stop");
    let command_id = calls.stops()[0].0.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::StopThread {
                command_id,
                result: Err(ClientError::runtime("the server refused")),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("stop-line").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Could not stop the run: the server refused"));
    assert!(visual.debug_bounds("composer-stop").is_some());
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 2);
}

#[gpui::test]
fn a10_e17_offline_disables_controls_and_sends_no_command(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "stop-offline");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(stop_texts::STOP_DISABLED_CONNECTION));
    click_selector(&mut visual, "composer-stop");
    assert!(calls.stops().is_empty());
    focus_root(&mut visual, window);
    support::key_down(&mut visual, "escape", false);
    support::key_up(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(calls.stops().is_empty());
}

#[gpui::test]
fn a18_b31_b33_e11_e12_shortcut_ignores_text_repeat_and_no_work(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "shortcut");
    focus_composer(&mut visual, window);
    visual.simulate_input("text");
    support::draw(&mut visual);
    support::press(&mut visual, "escape");
    assert!(calls.stops().is_empty());
    set_composer_text(&mut visual, window, "");
    focus_root(&mut visual, window);
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 1);
    support::key_down(&mut visual, "escape", true);
    support::key_up(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 1);
    advance_stop_clock(&mut visual, 10);
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 2);
    assert_ne!(calls.stops()[0].0, calls.stops()[1].0);
    apply_status(&mut visual, window, "interrupted", Vec::new());
    support::press(&mut visual, "escape");
    assert_eq!(calls.stops().len(), 2);
}

fn environment_with_stop_chord(chord: &str) -> EnvironmentViewData {
    let now = Instant::now();
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    let token = match actions.as_slice() {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected subscribe, got {other:?}"),
    };
    let snapshot = EnvironmentSnapshot {
        environment_profile: json!({"environment_identity": "env-1", "display_name": "Workstation", "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": "0.1.0", "protocol_version": 1}),
        server_settings: json!({"display_name": "Workstation"}),
        keyboard_bindings: json!({"effective": [{"action": STOP_WORK_ACTION, "chord": chord}], "problems": []}),
        provider_records: json!([]),
        local_agent_settings: json!([]),
        startup_report: None,
    };
    let event = EnvironmentEvent::Snapshot(token, Box::new(snapshot));
    controller.apply(event, now).0.view().clone()
}

fn custom_stop_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-shift-s"
    } else {
        "ctrl-shift-s"
    }
}

#[gpui::test]
fn a18_shortcut_chord_comes_from_stored_bindings(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "custom-chord");
    let data = environment_with_stop_chord("primary+shift+s");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(data, cx);
    });
    focus_root(&mut visual, window);
    support::press(&mut visual, "escape");
    assert!(calls.stops().is_empty());
    support::press(&mut visual, custom_stop_key());
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a25_settings_screen_escape_closes_screen_before_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "settings-escape");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
    assert!(calls.stops().is_empty());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a25_b31_work_panel_overlay_closes_and_focus_wins_over_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "panel-escape");
    visual.simulate_resize(size(px(700.0), px(700.0)));
    visual.run_until_parked();
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(calls.stops().is_empty());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn a18_b31_work_panel_focus_blocks_stop_shortcut(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "panel-focus");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        let focus = view.work_panel_panel_focus().clone();
        window.focus(&focus, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert!(calls.stops().is_empty());
}

#[gpui::test]
fn s2_stop_session_in_a_survives_b_and_ends_from_catalog_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "session-across-thread");
    click_selector(&mut visual, "composer-stop");
    assert_eq!(calls.stops().len(), 1);
    assert!(visual.debug_bounds("stop-line").is_some());
    open_route_only(&mut visual, window, OTHER_THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_none());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    open_route_only(&mut visual, window, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_some());
    open_route_only(&mut visual, window, OTHER_THREAD_ID);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "interrupted"));
    open_route_only(&mut visual, window, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_none());
    assert!(!with_main_view(
        &mut visual,
        window,
        |view, _window, _cx| view.stop_timer_running()
    ));
}

#[gpui::test]
fn v1_double_click_on_stop_sends_nothing_and_single_click_stops(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, calls) = open_running_thread(cx, "stop-click-count");
    click_selector_with_count(&mut visual, "composer-stop", 2);
    assert!(calls.stops().is_empty());
    click_selector_with_count(&mut visual, "composer-stop", 1);
    assert_eq!(calls.stops().len(), 1);
}

#[gpui::test]
fn b46_stop_line_uses_the_same_column_as_the_composer(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _calls) = open_running_thread(cx, "stop-line-column");
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let field = visual.debug_bounds("text-field").expect("composer field");
    assert!((line.size.width.as_f32() - field.size.width.as_f32()).abs() < 0.5);
    assert!((line.origin.x.as_f32() - field.origin.x.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn u2_stop_line_at_live_end_keeps_last_row_above_line(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _calls) =
        open_running_thread_with_items(cx, "stop-line-live-end", long_items());
    assert!(visual.debug_bounds("timeline-row-m20").is_some());
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row after line");
    assert!(
        last.origin.y.as_f32() + last.size.height.as_f32() <= line.origin.y.as_f32() + 0.5,
        "last row ends above line: last={last:?} line={line:?}"
    );
}

#[gpui::test]
fn u2_stop_line_above_live_end_keeps_first_visible_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "stop-line-above-end", long_items());
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual.debug_bounds("timeline-scroll-to-end").is_some(),
        "scrolled away from live end"
    );
    let (selector, before) = first_visible_row(&mut visual);
    click_selector(&mut visual, "composer-stop");
    let line = visual.debug_bounds("stop-line").expect("stop line");
    let control = visual
        .debug_bounds("timeline-scroll-to-end")
        .expect("scroll control");
    assert!(
        control.origin.y.as_f32() + control.size.height.as_f32() <= line.origin.y.as_f32() + 0.5,
        "scroll control above line: control={control:?} line={line:?}"
    );
    let with_line = visual.debug_bounds(selector).expect("first row after line");
    assert!(
        (with_line.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5,
        "first visible row stays when line comes"
    );
    apply_catalog(&mut visual, window, catalog(RUN_ID, "interrupted"));
    assert!(visual.debug_bounds("stop-line").is_none());
    let after_end = visual
        .debug_bounds(selector)
        .expect("first row after line leaves");
    assert!(
        (after_end.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5,
        "first visible row stays when line leaves"
    );
}

#[gpui::test]
fn b47_failed_notice_keeps_first_visible_row_when_closed_by_person_and_next_run(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-keeps-place", long_items());
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let with_notice = visual.debug_bounds(selector).expect("row with notice");
    assert!((with_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let without_notice = visual.debug_bounds(selector).expect("row after notice");
    assert!((without_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    apply_catalog(&mut visual, window, catalog("r2", "failed"));
    apply_projection(
        &mut visual,
        window,
        projection("r2", "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let second_notice = visual
        .debug_bounds(selector)
        .expect("row with second notice");
    assert!((second_notice.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
    apply_catalog(&mut visual, window, catalog("r3", "preparing"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let after_new_run = visual.debug_bounds(selector).expect("row after next run");
    assert!((after_new_run.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn b47_notice_at_upper_end_close_cannot_scroll_back_and_rows_move(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-upper-end", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    let notice = visual
        .debug_bounds("run-failure-notice")
        .expect("notice at live end");
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 300.0)),
        ..Default::default()
    });
    draw_settled(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let after = visual
        .debug_bounds(selector)
        .expect("row at upper end after close");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    // At the upper end the list cannot scroll back, so the rows move up.
    assert!(
        (moved - notice.size.height.as_f32()).abs() < 1.0,
        "rows move by the notice height at the upper end: moved={moved} notice={:?}",
        notice.size.height
    );
}

#[gpui::test]
fn b47_notice_at_live_end_keeps_last_row_above_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-live-end", long_items());
    assert!(visual.debug_bounds("timeline-row-m20").is_some());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let field = visual.debug_bounds("text-field").expect("composer field");
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row with notice");
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() <= field.origin.y.as_f32() + 0.5);
    click_selector(&mut visual, "run-failure-notice-close");
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_none());
    let last = visual
        .debug_bounds("timeline-row-m20")
        .expect("last row after notice");
    assert!(last.origin.y.as_f32() + last.size.height.as_f32() <= field.origin.y.as_f32() + 0.5);
}

/// The height of the notice has a half pixel and the kept offset is a whole
/// pixel, so the first return can move a row by half a pixel.
const PLACE_TOLERANCE: f32 = 1.0;
/// Returns after the first one keep the same whole offset, so nothing adds up.
const DRIFT_TOLERANCE: f32 = 0.1;
const VISIT_ROUNDS: usize = 10;
const SWITCH_ROUNDS: usize = 3;

/// Checks one return against the first place and against the first return.
fn assert_kept_place(
    visual: &mut VisualTestContext,
    selector: &'static str,
    before: Bounds<Pixels>,
    first_return: &mut Option<f32>,
    values: &str,
) {
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let now = place_values(visual, selector);
    let after = visual.debug_bounds(selector).expect("row after return");
    let after = after.origin.y.as_f32();
    assert!(
        (after - before.origin.y.as_f32()).abs() <= PLACE_TOLERANCE,
        "the row left its place: {selector} {values}, after: {now}"
    );
    let first = *first_return.get_or_insert(after);
    assert!(
        (after - first).abs() < DRIFT_TOLERANCE,
        "the row drifts: {selector} first return: {first}, {values}, after: {now}"
    );
}

/// The values of one kept place check, so that a red run tells more.
fn place_values(visual: &mut VisualTestContext, selector: &'static str) -> String {
    let notice = visual
        .debug_bounds("run-failure-notice")
        .map(|bounds| (bounds.origin.y, bounds.size.height));
    let field = visual
        .debug_bounds("text-field")
        .map(|bounds| bounds.origin.y);
    let row = visual.debug_bounds(selector).map(|bounds| bounds.origin.y);
    format!("row={row:?} notice={notice:?} field={field:?}")
}

#[gpui::test]
fn y2_failed_notice_keeps_place_after_ten_visits(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-visit-place", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    let values_before = place_values(&mut visual, selector);
    let mut first_return = None;
    for round in 0..VISIT_ROUNDS {
        open_route_only(&mut visual, window, OTHER_THREAD_ID);
        draw_settled(&mut visual);
        open_route_only(&mut visual, window, THREAD_ID);
        let values_no_data = place_values(&mut visual, selector);
        apply_projection(
            &mut visual,
            window,
            projection(RUN_ID, "failed", long_items()),
        );
        draw_settled(&mut visual);
        let values = format!("round={round} before: {values_before}, no data: {values_no_data}");
        assert_kept_place(&mut visual, selector, before, &mut first_return, &values);
    }
}

#[gpui::test]
fn y2_failed_thread_to_failed_thread_and_back_keeps_place(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-switch-place", long_items());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    let values_before = place_values(&mut visual, selector);
    apply_catalog(&mut visual, window, failed_threads_catalog());
    draw_settled(&mut visual);
    let mut first_return = None;
    for round in 0..SWITCH_ROUNDS {
        open_route_only(&mut visual, window, OTHER_THREAD_ID);
        draw_settled(&mut visual);
        assert!(visual.debug_bounds("run-failure-notice").is_some());
        open_route_only(&mut visual, window, THREAD_ID);
        let values_no_data = place_values(&mut visual, selector);
        apply_projection(
            &mut visual,
            window,
            projection(RUN_ID, "failed", long_items()),
        );
        draw_settled(&mut visual);
        let values = format!("round={round} before: {values_before}, no data: {values_no_data}");
        assert_kept_place(&mut visual, selector, before, &mut first_return, &values);
    }
}

#[gpui::test]
fn y2_thread_fails_while_open_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-fails-open", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection(
        &mut visual,
        window,
        projection(RUN_ID, "failed", long_items()),
    );
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual.debug_bounds(selector).expect("row after failure");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_catalog_then_thread_no_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-catalog", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection_now(&mut visual, window, failure_projection());
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw catalog order");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_thread_then_catalog_no_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-thread", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_projection_now(&mut visual, window, failure_projection());
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw thread order");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}

#[gpui::test]
fn y4_notice_third_update_before_draw_keeps_first_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) =
        open_running_thread_with_items(cx, "notice-no-draw-third", long_items());
    scroll_to_middle(&mut visual);
    let (selector, before) = first_visible_row(&mut visual);
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    apply_projection_now(&mut visual, window, failure_projection());
    apply_catalog_now(&mut visual, window, catalog(RUN_ID, "failed"));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds("run-failure-notice").is_some());
    let after = visual
        .debug_bounds(selector)
        .expect("row after no-draw third update");
    assert!((after.origin.y.as_f32() - before.origin.y.as_f32()).abs() < 0.5);
}
