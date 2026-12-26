#![allow(dead_code)]
//! Shared helpers for stop view and run failure notice place tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::route_view::ThreadData;
use raktar_app::stop_host::StopCall;
use raktar_client::{CatalogPhase, EmergencyStopInput, StopThreadInput, ThreadPhase};
use serde_json::{Value, json};

use super::composer::*;

pub const RUN_ID: &str = "r1";

#[derive(Default)]
pub struct RecordingStopCall {
    stops: Mutex<Vec<(String, StopThreadInput)>>,
    emergencies: Mutex<Vec<(String, EmergencyStopInput)>>,
}

impl RecordingStopCall {
    pub fn stops(&self) -> Vec<(String, StopThreadInput)> {
        self.stops.lock().expect("stops lock").clone()
    }

    pub fn emergencies(&self) -> Vec<(String, EmergencyStopInput)> {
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

pub fn catalog(run_id: &str, status: &str) -> CatalogData {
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

pub fn failed_threads_catalog() -> CatalogData {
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

pub fn projection(run_id: &str, status: &str, items: Vec<Value>) -> Value {
    run_projection(run_id, status, None, false, items)
}

pub fn run_projection(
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

pub fn thread_data(thread_id: &str, revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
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

pub fn apply_catalog(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    super::draw(visual);
}

pub fn apply_projection(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    projection: Value,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, 2, projection)), cx);
    });
    super::draw(visual);
}

pub fn apply_catalog_now(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
}

pub fn apply_projection_now(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    projection: Value,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, 3, projection)), cx);
    });
}

pub fn apply_status(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    status: &str,
    items: Vec<Value>,
) {
    apply_catalog(visual, window, catalog(RUN_ID, status));
    apply_projection(visual, window, projection(RUN_ID, status, items));
}

pub fn open_running_thread(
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

pub fn open_running_thread_with_items(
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
    super::draw(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    super::draw(&mut visual);
    apply_projection(&mut visual, window, projection(RUN_ID, "running", items));
    super::activate(&mut visual);
    super::draw(&mut visual);
    let calls = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_stop_call(calls.clone());
    });
    (dir, window, visual, calls)
}

pub fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    super::draw(visual);
}

pub fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        super::draw(visual);
    }
}

pub fn scroll_to_middle(visual: &mut VisualTestContext) {
    let scroll_at = point(px(600.0), px(300.0));
    visual.simulate_mouse_move(scroll_at, None::<MouseButton>, Modifiers::default());
    super::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: scroll_at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    draw_settled(visual);
}

pub fn click_selector_with_count(
    visual: &mut VisualTestContext,
    selector: &'static str,
    count: usize,
) {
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
    super::draw(visual);
}

pub fn advance_stop_clock(visual: &mut VisualTestContext, seconds: u64) {
    visual
        .executor()
        .advance_clock(Duration::from_secs(seconds));
    visual.run_until_parked();
    super::draw(visual);
    visual.run_until_parked();
    super::draw(visual);
}

pub fn focus_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        if let Some(composer) = view.composer_view() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    });
    super::draw(visual);
}

pub fn open_route_only(visual: &mut VisualTestContext, window: AnyWindowHandle, thread_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    super::draw(visual);
}

pub const LONG_ROW_SELECTORS: [&str; 20] = [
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

pub fn long_items() -> Vec<Value> {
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

pub fn failure_projection() -> Value {
    let mut items = long_items();
    items.push(json!({
        "item_id": "error-1", "thread_id": THREAD_ID, "run_id": RUN_ID,
        "ordinal": 21, "type": "error", "status": "failed",
        "body": {"tag": "transport-closed", "message": "the connection closed"},
        "updated_at": "2026-12-23T18:00:00Z"
    }));
    projection(RUN_ID, "failed", items)
}

pub fn first_visible_row(visual: &mut VisualTestContext) -> (&'static str, Bounds<Pixels>) {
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
