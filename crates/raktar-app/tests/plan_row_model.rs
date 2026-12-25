//! Timeline model and long-plan window tests for plan rows. Spec 11 B18, B19, B63, A18 and 05 B25.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::TIMELINE_TOOL_DETAIL_MAX_HEIGHT;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::composer;
use support::timeline_model::{
    TimelineRow, ToolRowKind, item, message, model_with, run, thread_data, tool_rows,
};

const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const RUN_ID: &str = "r1";
const ITEM_TYPE_PLAN: &str = "plan";
const ITEM_TYPE_COMMAND: &str = "command";
const STATUS_RUNNING: &str = "running";
const STATUS_COMPLETED: &str = "completed";
const STEP_ONE: &str = "Step one done";
const STEP_TWO: &str = "Step two running";
const STEP_THREE: &str = "Step three pending";
const STEP_FOUR: &str = "Step four pending";
const PLAN_COUNT_LABEL: &str = "Plan: 1 of 4 steps done";
const PLAN_ZERO_LABEL: &str = "Plan: 0 of 0 steps done";
const TOOL_HEADER_PREFIX: &str = "timeline-tool-header-";
const TOOL_DETAIL_PREFIX: &str = "timeline-tool-detail-";
const TOOL_DETAIL_TEXT_PREFIX: &str = "timeline-tool-detail-text-";
const LONG_PLAN_STEP_COUNT: usize = 30;
const BOUNDS_TOLERANCE: f32 = 1.0;

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-plan-model-{name}-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(dir);
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn four_steps_body() -> Value {
    json!({
        "steps": [
            {"text": STEP_ONE, "state": "completed"},
            {"text": STEP_TWO, "state": "running"},
            {"text": STEP_THREE, "state": "pending"},
            {"text": STEP_FOUR, "state": "pending"}
        ]
    })
}

fn empty_steps_body() -> Value {
    json!({"steps": []})
}

fn assistant_final(ordinal: u64) -> Value {
    message(
        "a1",
        "assistant",
        ordinal,
        STATUS_COMPLETED,
        "Final answer.",
        "t",
        "t",
    )
}

fn command_item(id: &str, ordinal: u64, title: &str) -> Value {
    item(
        id,
        RUN_ID,
        ordinal,
        ITEM_TYPE_COMMAND,
        STATUS_COMPLETED,
        json!({"title": title}),
    )
}

fn plan_item(id: &str, ordinal: u64, status: &str, body: Value) -> Value {
    item(id, RUN_ID, ordinal, ITEM_TYPE_PLAN, status, body)
}

fn local_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Plan project".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Plan thread".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn open_fresh_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    let before = cx.windows().len();
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[before];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn items_with_plan(body: Value) -> Vec<Value> {
    vec![
        assistant_final(1),
        command_item("c1", 2, "first"),
        plan_item("p1", 3, STATUS_RUNNING, body),
        command_item("c2", 4, "second"),
    ]
}

#[test]
fn b63_b18_b19_a18_a25_empty_plan_update_shows_zero_of_zero_closes_detail_and_stays_below_final() {
    let before = items_with_plan(four_steps_body());
    let mut model = model_with(thread_data(
        1,
        vec![run(RUN_ID, STATUS_RUNNING)],
        before.clone(),
    ));
    model.toggle_open_row("p1");
    model.apply_thread_data(Some(&thread_data(
        2,
        vec![run(RUN_ID, STATUS_RUNNING)],
        before,
    )));
    assert!(model.is_row_open("p1"));
    assert!(model.tool_detail("p1").is_some());

    let cleared = items_with_plan(empty_steps_body());
    model.apply_thread_data(Some(&thread_data(
        3,
        vec![run(RUN_ID, STATUS_RUNNING)],
        cleared.clone(),
    )));
    let plan = tool_rows(model.rows())
        .into_iter()
        .find(|row| row.item_id == "p1")
        .expect("plan row stays at its place");
    assert_eq!(plan.kind, ToolRowKind::Plan);
    assert_eq!(plan.label, PLAN_ZERO_LABEL);
    assert!(!plan.has_detail);
    assert!(plan.plan_open);
    assert!(!model.is_row_open("p1"));
    assert!(model.tool_detail("p1").is_none());

    model.apply_thread_data(Some(&thread_data(
        4,
        vec![run(RUN_ID, STATUS_COMPLETED)],
        cleared,
    )));
    let visible = tool_rows(model.rows());
    assert!(visible.iter().any(|row| row.item_id == "p1"));
    assert!(!visible.iter().any(|row| row.item_id == "c1"));
    assert!(!visible.iter().any(|row| row.item_id == "c2"));
}

fn opened_plan_model(items: Vec<Value>) -> support::timeline_model::TimelineModel {
    let mut model = model_with(thread_data(
        1,
        vec![run(RUN_ID, STATUS_RUNNING)],
        items.clone(),
    ));
    model.toggle_open_row("p1");
    model.apply_thread_data(Some(&thread_data(
        2,
        vec![run(RUN_ID, STATUS_RUNNING)],
        items,
    )));
    assert!(model.is_row_open("p1"));
    assert!(model.tool_detail("p1").is_some());
    model
}

#[test]
fn b63_b18_b19_a18_all_cancelled_plan_shows_zero_of_zero_and_folds_at_run_end() {
    let before = vec![
        assistant_final(1),
        plan_item("p1", 2, STATUS_RUNNING, four_steps_body()),
    ];
    let mut model = opened_plan_model(before);
    let cancelled = vec![
        assistant_final(1),
        plan_item("p1", 2, STATUS_COMPLETED, empty_steps_body()),
    ];
    model.apply_thread_data(Some(&thread_data(
        3,
        vec![run(RUN_ID, STATUS_RUNNING)],
        cancelled.clone(),
    )));
    let plan = tool_rows(model.rows())
        .into_iter()
        .find(|row| row.item_id == "p1")
        .expect("plan row stays at its place");
    assert_eq!(plan.label, PLAN_ZERO_LABEL);
    assert!(!plan.has_detail);
    assert!(!plan.plan_open);
    assert!(!model.is_row_open("p1"));
    assert!(model.tool_detail("p1").is_none());
    model.apply_thread_data(Some(&thread_data(
        4,
        vec![run(RUN_ID, STATUS_COMPLETED)],
        cancelled,
    )));
    assert!(
        model
            .rows()
            .iter()
            .any(|row| matches!(row, TimelineRow::Fold(_)))
    );
    assert!(
        !tool_rows(model.rows())
            .iter()
            .any(|row| row.item_id == "p1")
    );
}

#[test]
fn b63_b18_b19_a18_removed_plan_keeps_row_counts_and_open_detail_view() {
    let before = vec![
        assistant_final(1),
        command_item("c1", 2, "a"),
        plan_item("p1", 3, STATUS_RUNNING, four_steps_body()),
        command_item("c2", 4, "b"),
    ];
    let mut model = model_with(thread_data(1, vec![run(RUN_ID, STATUS_RUNNING)], before));
    model.toggle_open_row("p1");
    let removed = vec![
        assistant_final(1),
        command_item("c1", 2, "a"),
        plan_item("p1", 3, STATUS_COMPLETED, four_steps_body()),
        command_item("c2", 4, "b"),
    ];
    model.apply_thread_data(Some(&thread_data(
        2,
        vec![run(RUN_ID, STATUS_RUNNING)],
        removed.clone(),
    )));
    let plan = tool_rows(model.rows())
        .into_iter()
        .find(|row| row.item_id == "p1")
        .expect("plan row stays standalone");
    assert_eq!(plan.kind, ToolRowKind::Plan);
    assert!(plan.label.contains(PLAN_COUNT_LABEL));
    assert!(plan.label.contains(STEP_TWO));
    assert!(plan.has_detail);
    assert!(!plan.plan_open);
    assert!(model.is_row_open("p1"));
    let detail = model.tool_detail("p1").expect("open plan detail");
    for expected in [STEP_ONE, STEP_TWO, STEP_THREE, STEP_FOUR] {
        assert!(detail.iter().any(|part| part.text.contains(expected)));
    }
    model.apply_thread_data(Some(&thread_data(
        3,
        vec![run(RUN_ID, STATUS_COMPLETED)],
        removed,
    )));
    assert!(
        !tool_rows(model.rows())
            .iter()
            .any(|row| row.item_id == "p1")
    );
}

#[test]
fn b63_b19_initial_empty_and_all_cancelled_plans_show_zero_of_zero_rows() {
    let running_items = vec![
        assistant_final(1),
        plan_item("p-empty", 2, STATUS_RUNNING, empty_steps_body()),
    ];
    let running_model = model_with(thread_data(
        1,
        vec![run(RUN_ID, STATUS_COMPLETED)],
        running_items,
    ));
    let running_plan = tool_rows(running_model.rows())
        .into_iter()
        .find(|row| row.item_id == "p-empty")
        .expect("running empty plan stays visible below final message");
    assert_eq!(running_plan.label, PLAN_ZERO_LABEL);
    assert!(!running_plan.has_detail);
    assert!(running_plan.plan_open);

    let cancelled_items = vec![
        assistant_final(1),
        plan_item("p-cancelled", 2, STATUS_COMPLETED, empty_steps_body()),
    ];
    let cancelled_model = model_with(thread_data(
        1,
        vec![run(RUN_ID, STATUS_RUNNING)],
        cancelled_items.clone(),
    ));
    let cancelled_plan = tool_rows(cancelled_model.rows())
        .into_iter()
        .find(|row| row.item_id == "p-cancelled")
        .expect("initial all-cancelled plan shows zero of zero");
    assert_eq!(cancelled_plan.label, PLAN_ZERO_LABEL);
    assert!(!cancelled_plan.has_detail);
    assert!(!cancelled_plan.plan_open);

    let folded_model = model_with(thread_data(
        2,
        vec![run(RUN_ID, STATUS_COMPLETED)],
        cancelled_items,
    ));
    assert!(
        !tool_rows(folded_model.rows())
            .iter()
            .any(|row| row.item_id == "p-cancelled")
    );
}

#[gpui::test]
fn b63_a18_long_plan_overflows_detail_box_in_window(cx: &mut TestAppContext) {
    let home = TempHome::new("long-plan");
    let (window, mut visual) = open_fresh_window(cx, home.path());
    let steps: Vec<Value> = (1..=LONG_PLAN_STEP_COUNT)
        .map(|index| {
            let state = if index == 1 {
                STATUS_RUNNING
            } else {
                "pending"
            };
            json!({"text": format!("Long plan step {index}"), "state": state})
        })
        .collect();
    let data = ThreadData {
        projection: Some(Arc::new(json!({
            "thread": {"thread_id": THREAD_ID, "title": "Plan thread"},
            "runs": [run(RUN_ID, STATUS_RUNNING)],
            "pending_requests": [],
            "items": [plan_item("p-long", 1, STATUS_RUNNING, json!({"steps": steps}))]
        }))),
        ..thread_data(1, Vec::new(), Vec::new())
    };
    composer::with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-local".to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(local_catalog(), cx);
        view.apply_thread_data(Some(data), cx);
    });
    support::draw(&mut visual);
    let header = support::bounds_of(&mut visual, &format!("{TOOL_HEADER_PREFIX}p-long"))
        .expect("long plan header");
    visual.simulate_click(header.center(), Modifiers::default());
    support::draw(&mut visual);
    let outer = support::bounds_of(&mut visual, &format!("{TOOL_DETAIL_PREFIX}p-long"))
        .expect("detail box");
    let inner = support::bounds_of(&mut visual, &format!("{TOOL_DETAIL_TEXT_PREFIX}p-long"))
        .expect("detail text");
    assert!(outer.size.height.as_f32() <= TIMELINE_TOOL_DETAIL_MAX_HEIGHT + BOUNDS_TOLERANCE);
    assert!(inner.size.height.as_f32() > outer.size.height.as_f32() + BOUNDS_TOLERANCE);
}
