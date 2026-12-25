mod support;

use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, TestAppContext, VisualTestContext, Window, px, size,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::stream_controller::{StreamAction, StreamController};
use raktar_app::texts;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CatalogPhase, NOTE_DELAY, NOTE_STAY, ThreadNote, ThreadPhase, ThreadStreamEvent,
};
use raktar_wire::{TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate, Timestamp};
use serde_json::{Value, json};

const DRAW_PASSES: usize = 3;
const PIXEL_TOLERANCE: f32 = 1.0;
const WINDOW_WIDTH: f32 = 1000.0;
const WINDOW_HEIGHT: f32 = 600.0;
const SHORT_MESSAGES: u64 = 2;
const LONG_MESSAGES: u64 = 40;
const INITIAL_CURSOR: u64 = 1;
const MISMATCH_CURSOR: u64 = 2;
const REFRESH_CURSOR: u64 = 3;
const NON_FITTING_OFFSET: u64 = 99;
const INITIAL_ASSISTANT_TEXT: &str = "hello";
const MISMATCH_CHUNK_TEXT: &str = " world";
const REFRESHED_ASSISTANT_TEXT: &str = "hello world";
const RUNNING_ITEM_ID: &str = "a1";
const THREAD_ID: &str = "t1";
const RECORDED_AT: &str = "2026-12-25T10:00:00Z";
const UPDATED_AT: &str = "2026-12-25T10:01:00Z";

fn open_window(cx: &mut TestAppContext) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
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
    with_main(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    (window, visual)
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
    }
}

fn with_main(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>),
) {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window");
            view.update(cx, |view, cx| change(view, window, cx));
        })
        .expect("update main window");
}

fn thread_route() -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: THREAD_ID.to_string(),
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
            thread_id: THREAD_ID.to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn message_value(id: &str, role: &str, ordinal: u64, status: &str, text: &str) -> Value {
    let maker = if role == "user" { "user" } else { "agent" };
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {
            "role": role,
            "maker": maker,
            "text": text,
            "created_at": RECORDED_AT
        },
        "updated_at": UPDATED_AT
    })
}

fn snapshot_with_messages(
    total: u64,
    cursor: u64,
    assistant_text: &str,
    assistant_status: &str,
) -> ThreadSnapshot {
    let mut items = Vec::with_capacity(total as usize);
    for ordinal in 1..total {
        let id = format!("m{ordinal}");
        let role = if ordinal % 2 == 1 {
            "user"
        } else {
            "assistant"
        };
        let text = format!("History message {ordinal}");
        items.push(message_value(&id, role, ordinal, "completed", &text));
    }
    items.push(message_value(
        RUNNING_ITEM_ID,
        "assistant",
        total,
        assistant_status,
        assistant_text,
    ));
    let run_status = if assistant_status == "running" {
        "running"
    } else {
        "completed"
    };
    ThreadSnapshot {
        cursor,
        projection: json!({
            "thread": {"thread_id": THREAD_ID, "title": "Alpha"},
            "runs": [{"run_id": "r1", "ordinal": 1, "status": run_status}],
            "pending_requests": [],
            "items": items
        }),
        older_page_token: None,
        has_older_items: None,
    }
}

fn non_fitting_chunk_update() -> ThreadUpdate {
    let recorded_at = Timestamp::new(RECORDED_AT).expect("valid timestamp");
    ThreadUpdate {
        cursor: MISMATCH_CURSOR,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::Message,
            target_id: RUNNING_ITEM_ID.to_string(),
            offset: NON_FITTING_OFFSET,
            chunk: MISMATCH_CHUNK_TEXT.to_string(),
            recorded_at,
            is_final: Some(false),
            updated_at: None,
            pair_updated_at: None,
        }),
    }
}

fn open_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, window, cx| {
        view.open_route(thread_route(), window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw(visual);
}

fn apply_thread(visual: &mut VisualTestContext, window: AnyWindowHandle, data: ThreadData) {
    with_main(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    visual.run_until_parked();
    visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    visual.run_until_parked();
    draw(visual);
}

fn has_exact_aria_label(tree: &str, expected: &str) -> bool {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .any(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                == Some(expected)
        })
}

fn start_live_controller(now: Instant, total: u64) -> StreamController {
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some(THREAD_ID.to_string()), now);
    let initial = snapshot_with_messages(total, INITIAL_CURSOR, INITIAL_ASSISTANT_TEXT, "running");
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(initial), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    controller
}

fn trigger_mismatch_and_sync(
    controller: &mut StreamController,
    now: Instant,
) -> (Instant, ThreadData) {
    let actions =
        controller.thread_event(ThreadStreamEvent::Update(non_fitting_chunk_update()), now);
    assert!(actions.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: None,
            ..
        } if thread_id == THREAD_ID
    )));
    let delayed = now + NOTE_DELAY;
    let _ = controller.tick(delayed);
    let syncing_data = controller.thread_data().expect("syncing thread data");
    assert_eq!(syncing_data.phase, ThreadPhase::Synchronizing);
    assert_eq!(syncing_data.note, Some(ThreadNote::Syncing));
    (delayed, syncing_data)
}

fn settle_with_fresh_snapshot(
    controller: &mut StreamController,
    total: u64,
    delayed: Instant,
) -> ThreadData {
    let fresh =
        snapshot_with_messages(total, REFRESH_CURSOR, REFRESHED_ASSISTANT_TEXT, "completed");
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(fresh), delayed);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, delayed);
    let _ = controller.tick(delayed + NOTE_STAY);
    let settled = controller.thread_data().expect("settled thread data");
    assert_eq!(settled.phase, ThreadPhase::Live);
    assert_eq!(settled.note, None);
    settled
}

// Area 11 A7 (B23, B24, E11). Non-fitting text update triggers fresh snapshot and syncing note.
#[gpui::test]
fn task_476_11_a7_b24_e11_text_mismatch_requests_snapshot_and_shows_syncing_note(
    cx: &mut TestAppContext,
) {
    let now = Instant::now();
    let mut controller = start_live_controller(now, SHORT_MESSAGES);
    let (window, mut visual) = open_window(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(&mut visual);
    let live_data = controller.thread_data().expect("live thread data");
    open_thread(&mut visual, window, live_data);
    assert!(visual.debug_bounds("timeline-row-a1").is_some());
    assert!(visual.debug_bounds("timeline-note").is_none());

    let (delayed, syncing_data) = trigger_mismatch_and_sync(&mut controller, now);
    apply_thread(&mut visual, window, syncing_data);
    let kept_row = visual
        .debug_bounds("timeline-row-a1")
        .expect("kept running assistant row");
    let note_bounds = visual
        .debug_bounds("timeline-note")
        .expect("timeline syncing note");
    assert!(note_bounds.origin.y.as_f32() >= kept_row.bottom().as_f32() - PIXEL_TOLERANCE);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(INITIAL_ASSISTANT_TEXT));
    assert!(has_exact_aria_label(&tree, texts::TIMELINE_SYNCING_NOTE));

    let settled = settle_with_fresh_snapshot(&mut controller, SHORT_MESSAGES, delayed);
    apply_thread(&mut visual, window, settled);
    assert!(visual.debug_bounds("timeline-note").is_none());
    assert!(support::a11y_tree(&mut visual).contains(REFRESHED_ASSISTANT_TEXT));
}

// Area 11 A7 (B23, B24, E11). Long thread text mismatch requests snapshot and shows syncing note.
#[gpui::test]
fn task_476_11_a7_e11_long_thread_text_mismatch_requests_snapshot_and_shows_syncing_note(
    cx: &mut TestAppContext,
) {
    let now = Instant::now();
    let mut controller = start_live_controller(now, LONG_MESSAGES);
    let (window, mut visual) = open_window(cx);
    visual.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    draw(&mut visual);
    let live_data = controller.thread_data().expect("live thread data");
    open_thread(&mut visual, window, live_data);
    assert!(visual.debug_bounds("timeline-row-a1").is_some());

    let (delayed, syncing_data) = trigger_mismatch_and_sync(&mut controller, now);
    apply_thread(&mut visual, window, syncing_data);
    let note_bounds = visual
        .debug_bounds("timeline-note")
        .expect("timeline syncing note");
    assert!(note_bounds.size.height.as_f32() > 0.0);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("History message"));
    assert!(has_exact_aria_label(&tree, texts::TIMELINE_SYNCING_NOTE));

    let settled = settle_with_fresh_snapshot(&mut controller, LONG_MESSAGES, delayed);
    apply_thread(&mut visual, window, settled);
    assert!(visual.debug_bounds("timeline-note").is_none());
    assert!(support::a11y_tree(&mut visual).contains(REFRESHED_ASSISTANT_TEXT));
}
