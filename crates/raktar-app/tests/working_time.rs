mod support;

use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, px, size};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::local_time::PresentTime;
use raktar_app::main_window::open_main_window;
use raktar_app::route_view::{ItemOverride, ItemOverrides, ThreadData};
use raktar_app::stop_texts;
use raktar_app::storage::FileStateStore;
use raktar_app::system_clock::AppClock;
use raktar_app::tool_row_texts;
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::composer::*;
use support::stop::{RecordingStopCall, click_selector};

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const BASE_TS: &str = "2026-12-24T15:32:00Z";
const RUN1_STARTED_TS: &str = "2026-12-24T15:31:10Z";
const RUN1_ENDED_TS: &str = "2026-12-24T15:31:11Z";
const RUN2_STARTED_TS: &str = "2026-12-24T15:31:30Z";
const RUN2_ENDED_TS: &str = "2026-12-24T15:31:31Z";
const THREAD_TITLE: &str = "answer";
const PROJECT_TITLE: &str = "project";
const SHORT_WINDOW_WIDTH: f32 = 900.0;
const SHORT_WINDOW_HEIGHT: f32 = 360.0;
const OVERFLOW_MESSAGE_COUNT: usize = 30;
const DRAW_PASSES: usize = 3;
const PIXEL_TOLERANCE: f32 = 1.0;

fn set_clock(visual: &mut VisualTestContext, seconds: i64) {
    visual.update(|_window, cx| {
        cx.set_global(AppClock(PresentTime::from_unix_seconds(seconds)));
    });
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn tick_clock(visual: &mut VisualTestContext, next_unix_sec: i64, step_secs: u64) {
    set_clock(visual, next_unix_sec);
    visual
        .executor()
        .advance_clock(Duration::from_secs(step_secs));
    visual.run_until_parked();
    draw_settled(visual);
}

fn msg(id: &str, run_id: &str, role: &str, ordinal: u64, status: &str, text: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": BASE_TS},
        "updated_at": BASE_TS
    })
}

fn cmd(id: &str, run_id: &str, ordinal: u64, status: &str, title: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": "command",
        "status": status,
        "body": {"title": title, "created_at": BASE_TS},
        "updated_at": BASE_TS
    })
}

fn run_json(
    run_id: &str,
    ordinal: u64,
    status: &str,
    user_message_id: &str,
    started_at: &str,
    completed_at: Option<&str>,
) -> Value {
    json!({
        "run_id": run_id,
        "thread_id": THREAD_ID,
        "ordinal": ordinal,
        "user_message_id": user_message_id,
        "status": status,
        "requested_at": started_at,
        "started_at": started_at,
        "completed_at": completed_at,
        "on_hold": false
    })
}

fn catalog_for(run_id: &str, status: &str, started_at: Option<i64>) -> CatalogData {
    let mut main = ThreadRow::plain(THREAD_ID, PROJECT_ID, THREAD_TITLE);
    main.presented_run = Some(PresentedRunRow {
        run_id: run_id.to_string(),
        status: status.to_string(),
        requested_at: started_at.and_then(|s| Timestamp::from_second(s).ok()),
        started_at: started_at.and_then(|s| Timestamp::from_second(s).ok()),
        completed_at: None,
    });
    let other = ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "idle");
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![main, other].into(),
    }
}

fn thread_data_with(
    thread_id: &str,
    revision: u64,
    projection: Arc<Value>,
    overrides: Option<Arc<ItemOverrides>>,
) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(THREAD_TITLE.to_string()),
        note: None,
        projection: Some(projection),
        item_overrides: overrides,
    }
}

fn open_timed_window(
    cx: &mut TestAppContext,
    name: &str,
    now_sec: i64,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(AppClock(PresentTime::from_unix_seconds(now_sec)));
    });
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn reopen_timed_window(
    cx: &mut TestAppContext,
    dir: &TempDir,
    now_sec: i64,
) -> (AnyWindowHandle, VisualTestContext) {
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(|app| {
        app.set_global(AppClock(PresentTime::from_unix_seconds(now_sec)));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);
    (window, visual)
}

fn apply_state(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
    data: ThreadData,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(&data.thread_id), window, cx);
        view.apply_thread_data(Some(data), cx);
    });
    draw_settled(visual);
}

fn step_28_runs(run3_status: &str) -> Vec<Value> {
    let mut run3 = run_json("r3", 3, run3_status, "u3", BASE_TS, None);
    if run3_status == "interrupted" {
        run3["stopped_by"] = json!("person");
        run3["completed_at"] = json!("2026-12-24T15:32:07Z");
    }
    vec![
        run_json(
            "r1",
            1,
            "completed",
            "u1",
            RUN1_STARTED_TS,
            Some(RUN1_ENDED_TS),
        ),
        run_json(
            "r2",
            2,
            "completed",
            "u2",
            RUN2_STARTED_TS,
            Some(RUN2_ENDED_TS),
        ),
        run3,
    ]
}

fn step_28_items(answer3_status: &str, answer3_text: &str, with_cmd: bool) -> Vec<Value> {
    let mut items = vec![
        msg("u1", "r1", "user", 1, "completed", "answer"),
        msg("a1", "r1", "assistant", 2, "completed", "First answer."),
        msg("u2", "r2", "user", 3, "completed", "ask"),
        cmd("c2", "r2", 4, "completed", "Run check"),
        msg("a2", "r2", "assistant", 5, "completed", "You said yes."),
        msg("u3", "r3", "user", 6, "completed", "wait"),
        msg("a3", "r3", "assistant", 7, answer3_status, answer3_text),
    ];
    if with_cmd {
        items.push(cmd("c3", "r3", 8, "running", "Wait for stop"));
    }
    items
}

fn projection_arc(runs: Vec<Value>, items: Vec<Value>) -> Arc<Value> {
    Arc::new(json!({
        "thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE},
        "runs": runs,
        "pending_requests": [],
        "items": items
    }))
}

fn has_aria_label(tree: &str, expected: &str) -> bool {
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

fn stream_third_run_to_step_28(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let streaming = projection_arc(
        step_28_runs("running"),
        step_28_items("running", "Waiting", false),
    );
    apply_state(
        visual,
        window,
        catalog_for("r3", "running", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 2, Arc::clone(&streaming), None),
    );
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a3".to_string(),
        item: msg("a3", "r3", "assistant", 7, "running", "Waiting for"),
    }));
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data_with(
                THREAD_ID,
                3,
                Arc::clone(&streaming),
                Some(Arc::new(overrides)),
            )),
            cx,
        );
    });
    draw_settled(visual);
    let waiting = projection_arc(
        step_28_runs("running"),
        step_28_items("completed", "Waiting for the stop.", true),
    );
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data_with(THREAD_ID, 4, waiting, None)), cx);
    });
    draw_settled(visual);
}

fn assert_timer_active(visual: &mut VisualTestContext, window: AnyWindowHandle, expected: bool) {
    let active = with_main_view(visual, window, |view, _, cx| view.timeline_timer_active(cx));
    assert_eq!(active, expected, "timeline timer active state");
}

fn two_completed_runs_projection() -> Arc<Value> {
    projection_arc(
        vec![
            run_json(
                "r1",
                1,
                "completed",
                "u1",
                RUN1_STARTED_TS,
                Some(RUN1_ENDED_TS),
            ),
            run_json(
                "r2",
                2,
                "completed",
                "u2",
                RUN2_STARTED_TS,
                Some(RUN2_ENDED_TS),
            ),
        ],
        vec![
            msg("u1", "r1", "user", 1, "completed", "answer"),
            msg("a1", "r1", "assistant", 2, "completed", "First answer."),
            msg("u2", "r2", "user", 3, "completed", "ask"),
            msg("a2", "r2", "assistant", 4, "completed", "You said yes."),
        ],
    )
}

// Reproduces #616 (11 B21): run 1 and run 2 end, run 3 streams and runs a command while counting on.
#[gpui::test]
fn b21_third_run_counts_on_with_streaming_text_and_running_command(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_timed_window(cx, "step28", BASE_UNIX_SEC);
    apply_state(
        &mut visual,
        window,
        catalog_for("r2", "completed", Some(BASE_UNIX_SEC - 30)),
        thread_data_with(THREAD_ID, 1, two_completed_runs_projection(), None),
    );
    assert_timer_active(&mut visual, window, false);
    stream_third_run_to_step_28(&mut visual, window);
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 0s"
    ));
    for second in 1..=6_i64 {
        tick_clock(&mut visual, BASE_UNIX_SEC + second, 1);
        let tree = support::a11y_tree(&mut visual);
        let expected_timeline = format!("Working for {second}s");
        let expected_sidebar = format!("{THREAD_TITLE}, Working, {second}s, Open");
        assert!(
            has_aria_label(&tree, &expected_timeline),
            "timeline missing {expected_timeline:?} at second {second}: {tree}"
        );
        assert!(
            has_aria_label(&tree, &expected_sidebar),
            "sidebar missing {expected_sidebar:?} at second {second}: {tree}"
        );
    }
    let stopped = projection_arc(
        step_28_runs("interrupted"),
        step_28_items("completed", "Waiting for the stop.", false),
    );
    apply_state(
        &mut visual,
        window,
        catalog_for("r3", "interrupted", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 5, stopped, None),
    );
    assert_timer_active(&mut visual, window, false);
}

fn active_run_projection() -> Arc<Value> {
    projection_arc(
        vec![run_json("r1", 1, "running", "u1", BASE_TS, None)],
        vec![
            msg("u1", "r1", "user", 1, "completed", "wait"),
            cmd("c1", "r1", 2, "running", "Wait for stop"),
        ],
    )
}

fn idle_other_thread() -> ThreadData {
    let proj = Arc::new(json!({
        "thread": {"thread_id": OTHER_THREAD_ID, "title": "idle"},
        "runs": [],
        "pending_requests": [],
        "items": []
    }));
    thread_data_with(OTHER_THREAD_ID, 1, proj, None)
}

// 11 B21: counts after thread switch, app restart during a run, and return from background.
#[gpui::test]
fn b21_counts_after_thread_switch_restart_and_background(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_timed_window(cx, "switch-restart-bg", BASE_UNIX_SEC);
    let active_proj = active_run_projection();
    let cat = catalog_for("r1", "running", Some(BASE_UNIX_SEC));
    apply_state(
        &mut visual,
        window,
        cat.clone(),
        thread_data_with(THREAD_ID, 1, Arc::clone(&active_proj), None),
    );
    apply_state(&mut visual, window, cat.clone(), idle_other_thread());
    assert_timer_active(&mut visual, window, false);
    tick_clock(&mut visual, BASE_UNIX_SEC + 4, 4);
    apply_state(
        &mut visual,
        window,
        cat.clone(),
        thread_data_with(THREAD_ID, 2, Arc::clone(&active_proj), None),
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 4s"
    ));
    tick_clock(&mut visual, BASE_UNIX_SEC + 5, 1);
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 5s"
    ));

    visual.deactivate_window();
    visual.run_until_parked();
    set_clock(&mut visual, BASE_UNIX_SEC + 20);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    draw_settled(&mut visual);
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 20s"
    ));

    drop(visual);
    cx.update(|app| app.shutdown());
    let (reopened, mut visual2) = reopen_timed_window(cx, &dir, BASE_UNIX_SEC + 30);
    apply_state(
        &mut visual2,
        reopened,
        cat,
        thread_data_with(THREAD_ID, 1, active_proj, None),
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual2),
        "Working for 30s"
    ));
    tick_clock(&mut visual2, BASE_UNIX_SEC + 32, 2);
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual2),
        "Working for 32s"
    ));
}

// 11 B76 to B78: activity note and folded activity note update in the rendered window on tick.
#[gpui::test]
fn b76_b77_b78_activity_note_and_folded_activity_note_update_in_window(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_timed_window(cx, "activity-note", BASE_UNIX_SEC);
    let starting_plain = projection_arc(
        vec![run_json("r1", 1, "starting", "u1", BASE_TS, None)],
        vec![msg("u1", "r1", "user", 1, "completed", "go")],
    );
    apply_state(
        &mut visual,
        window,
        catalog_for("r1", "starting", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 1, starting_plain, None),
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        tool_row_texts::THINKING_WORKING
    ));
    tick_clock(&mut visual, BASE_UNIX_SEC + 1, 1);
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        tool_row_texts::THINKING_START
    ));

    set_clock(&mut visual, BASE_UNIX_SEC);
    let folded_failed = projection_arc(
        vec![run_json("r2", 2, "starting", "u2", BASE_TS, None)],
        vec![
            msg("u2", "r2", "user", 1, "completed", "retry"),
            cmd("c1", "r2", 2, "completed", "First step"),
            cmd("c2", "r2", 3, "failed", "Second step"),
        ],
    );
    apply_state(
        &mut visual,
        window,
        catalog_for("r2", "starting", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 2, folded_failed, None),
    );
    let before = support::a11y_tree(&mut visual);
    assert!(before.contains(tool_row_texts::THINKING_WORKING));
    tick_clock(&mut visual, BASE_UNIX_SEC + 1, 1);
    let after = support::a11y_tree(&mut visual);
    assert!(
        after.contains(tool_row_texts::THINKING_START),
        "folded activity note did not update in window: {after}"
    );
    assert!(
        !after.contains(tool_row_texts::THINKING_WORKING),
        "stale activity note stayed in folded row aria label: {after}"
    );
}

fn stop_line_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _, _| {
        view.stop_line().map(|line| line.text.clone())
    })
}

fn assert_stop_line(visual: &mut VisualTestContext, window: AnyWindowHandle, expected: &str) {
    assert!(visual.debug_bounds("stop-line-text").is_some());
    assert_eq!(stop_line_text(visual, window).as_deref(), Some(expected));
}

// 13 A14, B46: stop line counts seconds in the window and stops its timer when the run ends.
#[gpui::test]
fn a14_b46_stop_line_counts_seconds_and_clears_at_run_end(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_timed_window(cx, "stop-line-time", BASE_UNIX_SEC);
    let calls = Arc::new(RecordingStopCall::default());
    with_main_view(&mut visual, window, |view, _, _| {
        view.set_stop_call(calls.clone());
    });
    apply_state(
        &mut visual,
        window,
        catalog_for("r1", "running", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 1, active_run_projection(), None),
    );
    click_selector(&mut visual, "composer-stop");
    assert_stop_line(&mut visual, window, "Stopping the run: 0s");
    assert!(support::a11y_tree(&mut visual).contains(stop_texts::STOP_LINE_PENDING_ARIA));
    tick_clock(&mut visual, BASE_UNIX_SEC + 1, 1);
    assert_stop_line(&mut visual, window, "Stopping the run: 1s");
    tick_clock(&mut visual, BASE_UNIX_SEC + 2, 1);
    assert_stop_line(&mut visual, window, "Stopping the run: 2s");
    tick_clock(&mut visual, BASE_UNIX_SEC + 10, 8);
    assert_stop_line(&mut visual, window, "The agent did not answer Stop: 10s");
    assert!(support::a11y_tree(&mut visual).contains(stop_texts::STOP_LINE_UNANSWERED_ARIA));
    assert!(visual.debug_bounds("stop-line-emergency-stop").is_some());
    tick_clock(&mut visual, BASE_UNIX_SEC + 11, 1);
    assert_stop_line(&mut visual, window, "The agent did not answer Stop: 11s");
    let ended = projection_arc(
        vec![run_json(
            "r1",
            1,
            "interrupted",
            "u1",
            BASE_TS,
            Some(BASE_TS),
        )],
        vec![msg("u1", "r1", "user", 1, "completed", "wait")],
    );
    apply_state(
        &mut visual,
        window,
        catalog_for("r1", "interrupted", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 2, ended, None),
    );
    assert!(visual.debug_bounds("stop-line").is_none());
    assert!(!with_main_view(&mut visual, window, |view, _, _| {
        view.stop_timer_running()
    }));
}

// 11 B21: overflowing timeline keeps the live working status row visible and counting on.
#[gpui::test]
fn b21_overflowing_timeline_counts_on_at_live_end(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_timed_window(cx, "overflow-time", BASE_UNIX_SEC);
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw_settled(&mut visual);
    let mut items = Vec::new();
    for index in 1..=OVERFLOW_MESSAGE_COUNT {
        items.push(msg(
            &format!("u{index}"),
            "r1",
            "user",
            index as u64,
            "completed",
            &format!("Earlier message {index}"),
        ));
    }
    let last_ordinal = (OVERFLOW_MESSAGE_COUNT + 1) as u64;
    items.push(msg(
        "u-live",
        "r2",
        "user",
        last_ordinal,
        "completed",
        "wait",
    ));
    items.push(cmd(
        "c-live",
        "r2",
        last_ordinal + 1,
        "running",
        "Wait for stop",
    ));
    let proj = projection_arc(
        vec![
            run_json(
                "r1",
                1,
                "completed",
                "u1",
                RUN1_STARTED_TS,
                Some(RUN1_ENDED_TS),
            ),
            run_json("r2", 2, "running", "u-live", BASE_TS, None),
        ],
        items,
    );
    apply_state(
        &mut visual,
        window,
        catalog_for("r2", "running", Some(BASE_UNIX_SEC)),
        thread_data_with(THREAD_ID, 1, proj, None),
    );
    assert!(visual.debug_bounds("timeline-row-u1").is_none());
    let status_bounds = visual
        .debug_bounds("timeline-tool-row-run-status:r2")
        .expect("live status row visible in overflowing timeline");
    assert!(
        status_bounds.origin.y.as_f32() >= -PIXEL_TOLERANCE
            && status_bounds.bottom().as_f32() <= SHORT_WINDOW_HEIGHT + PIXEL_TOLERANCE,
        "status row outside short viewport: {status_bounds:?}"
    );
    for second in 1..=4_i64 {
        tick_clock(&mut visual, BASE_UNIX_SEC + second, 1);
        let expected = format!("Working for {second}s");
        assert!(has_aria_label(&support::a11y_tree(&mut visual), &expected));
    }
}

fn held_approval_projection() -> Arc<Value> {
    Arc::new(json!({
        "thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE},
        "runs": [run_json("r1", 1, "running", "u1", BASE_TS, None)],
        "pending_requests": [{
            "request_id": "req-1",
            "kind": "command",
            "state": "pending",
            "answer_state": "live",
            "created_at": BASE_TS
        }],
        "items": [
            msg("u1", "r1", "user", 1, "completed", "ask"),
            {
                "item_id": "request:req-1",
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 2,
                "type": "approval_request",
                "status": "waiting",
                "body": {
                    "request_id": "req-1",
                    "kind": "command",
                    "detail": "cargo check",
                    "reason": "Need permission to run this command.",
                    "paths_unknown": false,
                    "started_at": BASE_TS
                },
                "updated_at": BASE_TS
            }
        ]
    }))
}

// 11 B21: an approval card held while typing and then revealed keeps the working time counting on.
#[gpui::test]
fn b21_held_approval_card_shows_while_working_time_counts_on(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_timed_window(cx, "approval-hold-time", BASE_UNIX_SEC);
    let cat = catalog_for("r1", "running", Some(BASE_UNIX_SEC));
    apply_state(
        &mut visual,
        window,
        cat.clone(),
        thread_data_with(THREAD_ID, 1, active_run_projection(), None),
    );
    support::stop::focus_composer(&mut visual, window);
    visual.simulate_input("note");
    draw_settled(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data_with(
                THREAD_ID,
                2,
                held_approval_projection(),
                None,
            )),
            cx,
        );
    });
    draw_settled(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 0s"
    ));
    tick_clock(&mut visual, BASE_UNIX_SEC + 1, 1);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_none()
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 1s"
    ));
    tick_clock(&mut visual, BASE_UNIX_SEC + 2, 1);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 2s"
    ));
    tick_clock(&mut visual, BASE_UNIX_SEC + 3, 1);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    assert!(has_aria_label(
        &support::a11y_tree(&mut visual),
        "Working for 3s"
    ));
}
