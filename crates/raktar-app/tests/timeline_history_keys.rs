//! Keyboard navigation and activation tests for older timeline history controls.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, Hsla, TestAppContext, VisualTestContext, Window, px, rgb,
    size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::{LIGHT_PALETTE, Palette, Theme};
use raktar_app::timeline_history::{
    HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome, HistoryPhase,
};
use raktar_app::timeline_history_texts as texts;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 700.0;
const DRAW_FRAMES: usize = 3;
const MAX_TAB_STEPS: usize = 60;
const COLOR_TOLERANCE: f32 = 0.01;
const MIN_ALPHA: f32 = 0.9;
const ORIGIN_TOLERANCE: f32 = 2.0;

#[derive(Clone, Default)]
struct RecordingPort {
    requests: Arc<Mutex<Vec<HistoryLoadRequest>>>,
}

impl RecordingPort {
    fn requests(&self) -> Vec<HistoryLoadRequest> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl HistoryLoadPort for RecordingPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.requests.lock().expect("requests lock").push(request);
        Ok(())
    }
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_FRAMES {
        support::draw(visual);
    }
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn short_message(ordinal: usize) -> Value {
    json!({
        "item_id": format!("m{ordinal}"),
        "thread_id": "t1",
        "run_id": format!("r{ordinal}"),
        "ordinal": ordinal as u64,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": format!("Message {ordinal}"),
            "created_at": "2027-01-15T08:00:00Z"
        },
        "updated_at": "2027-01-15T08:00:00Z"
    })
}

fn short_page(start: usize, end: usize) -> Vec<Value> {
    (start..=end).map(short_message).collect()
}

fn thread_snapshot(items: Vec<Value>, has_older_items: bool, token: Option<&str>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1", "title": "History"},
        "runs": [],
        "pending_requests": [],
        "items": items,
        "has_older_items": has_older_items,
        "older_page_token": token,
    });
    ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("History".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "History".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn setup_thread(
    cx: &mut TestAppContext,
    data: ThreadData,
) -> (AnyWindowHandle, VisualTestContext, RecordingPort) {
    let port = RecordingPort::default();
    let installed = port.clone();
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            None,
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    with_main(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.set_timeline_history_port(Box::new(installed), cx);
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(), cx);
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.apply_thread_data(Some(data), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    draw_frames(&mut visual);
    (window, visual, port)
}

fn has_focus_mark_quad(
    visual: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let Some(bounds) = visual.debug_bounds(selector) else {
        return false;
    };
    let mark = Hsla::from(rgb(palette.focus_mark));
    visual.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let matches_color = (quad.border_color.h - mark.h).abs() < COLOR_TOLERANCE
                && (quad.border_color.s - mark.s).abs() < COLOR_TOLERANCE
                && (quad.border_color.l - mark.l).abs() < COLOR_TOLERANCE
                && quad.border_color.a > MIN_ALPHA;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= ORIGIN_TOLERANCE && dy <= ORIGIN_TOLERANCE
        })
    })
}

fn tab_until_mark(
    visual: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        draw_frames(visual);
        if has_focus_mark_quad(visual, selector, palette) {
            return true;
        }
    }
    false
}

#[gpui::test]
fn a9_b31_b35_b60_b61_tab_reaches_history_and_retry_controls_and_keys_load(
    cx: &mut TestAppContext,
) {
    let initial = thread_snapshot(short_page(3, 4), true, Some("3"));
    let (window, mut visual, port) = setup_thread(cx, initial);

    assert!(tab_until_mark(
        &mut visual,
        texts::HISTORY_LOAD_CONTROL_ID,
        LIGHT_PALETTE
    ));
    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    let requests = port.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].token, "3");
    let phase = with_main(&mut visual, window, |view, _window, cx| {
        view.timeline_history_phase(cx)
    });
    assert!(matches!(phase, HistoryPhase::Loading { .. }));

    // Fail the load, Tab to the retry control, and press Space to retry and finish.
    let failed = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[0].request_id,
            "t1",
            "3",
            Err("temporary server error".to_string()),
            cx,
        )
    });
    assert!(failed);
    draw_frames(&mut visual);

    assert!(tab_until_mark(
        &mut visual,
        texts::HISTORY_RETRY_CONTROL_ID,
        LIGHT_PALETTE
    ));
    support::press(&mut visual, "space");
    draw_frames(&mut visual);
    let requests = port.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].token, "3");

    let applied = with_main(&mut visual, window, |view, _window, cx| {
        view.finish_timeline_history_load(
            requests[1].request_id,
            "t1",
            "3",
            Ok(HistoryPageOutcome {
                items: short_page(1, 2),
                next_cursor: None,
                has_older_items: false,
            }),
            cx,
        )
    });
    assert!(applied);
    support::draw_requested_frames(&mut visual, 15);
    assert!(support::bounds_of(&mut visual, texts::HISTORY_LOAD_CONTROL_ID).is_none());
    let m1 = support::bounds_of(&mut visual, "timeline-row-m1").expect("m1");
    let m3 = support::bounds_of(&mut visual, "timeline-row-m3").expect("m3");
    assert!(m1.top() < m3.top());
}
