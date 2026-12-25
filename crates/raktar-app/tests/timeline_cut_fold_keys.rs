//! Keyboard, screen reader, held-key and focus-recovery checks for cut-work folds. Spec 11 B73, B80.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, AppContext, Context, TestAppContext, VisualTestContext, Window};
use raktar_app::fold_texts::CUT_WORK_LABEL;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const RUN_ID: &str = "r1";
const ATT_ONE: &str = "att1";
const ATT_TWO: &str = "att2";
const COPY_U1_ID: &str = "timeline-copy-u1";
const CUT_HEADER_ID: &str = "timeline-fold-header-fold:cut:r1:att1";
const COPY_U2_ID: &str = "timeline-copy-u2";
const CMD_C1_HEADER_ID: &str = "timeline-tool-header-c1";
const CMD_C1_ROW_SELECTOR: &str = "timeline-tool-row-c1";
const STATE_CLOSED: &str = "Closed";
const STATE_OPEN: &str = "Open";
const TIME_0: &str = "2026-01-15T17:00:00Z";
const TIME_1: &str = "2026-01-15T17:00:02Z";
const TIME_2: &str = "2026-01-15T17:00:05Z";
const TIME_4: &str = "2026-01-15T17:00:10Z";
const TIME_5: &str = "2026-01-15T17:00:13Z";
const TIME_6: &str = "2026-01-15T17:00:16Z";
const TIME_7: &str = "2026-01-15T17:00:20Z";
const DRAW_PASSES: usize = 3;
const TAB_LIMIT: usize = 80;

fn open_window(cx: &mut TestAppContext) -> (AnyWindowHandle, VisualTestContext) {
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
    visual.update(|window, _| window.activate_window());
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

fn catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    }
}

fn steered_thread(revision: u64, status: &str, completed_at: Option<&str>) -> ThreadData {
    let mut run = json!({
        "run_id": RUN_ID,
        "ordinal": 1,
        "status": status,
        "user_message_id": "u1",
        "started_at": TIME_0,
        "current_attempt": ATT_TWO,
        "attempts": [
            {"attempt_id": ATT_ONE, "run_id": RUN_ID, "ordinal": 1, "status": "superseded", "reason": "initial", "provider_conversation_id": "conv-1"},
            {"attempt_id": ATT_TWO, "run_id": RUN_ID, "ordinal": 2, "status": status, "reason": "steer_restart", "provider_conversation_id": "conv-1"}
        ]
    });
    if let Some(done) = completed_at {
        run["completed_at"] = json!(done);
    }
    let mut items = vec![
        user_msg("u1", 1, "start", TIME_0),
        cmd_with_detail("c1", ATT_ONE, 2, "completed", "echo one", TIME_1, TIME_2),
        cmd_with_detail("c2", ATT_ONE, 3, "cancelled", "echo two", TIME_2, TIME_2),
        user_msg("u2", 4, "steer", TIME_4),
        cmd_with_detail("c3", ATT_TWO, 5, "completed", "echo three", TIME_5, TIME_6),
    ];
    if completed_at.is_some() {
        items.push(assistant_msg("a1", ATT_TWO, 6, "done", TIME_7));
    }
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": "Alpha"},
        "runs": [run],
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn user_msg(id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn assistant_msg(id: &str, attempt_id: &str, ordinal: u64, text: &str, time: &str) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": time},
        "updated_at": time
    })
}

fn cmd_with_detail(
    id: &str,
    attempt_id: &str,
    ordinal: u64,
    status: &str,
    command: &str,
    start: &str,
    end: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "attempt_id": attempt_id,
        "ordinal": ordinal,
        "type": "command",
        "status": status,
        "body": {"title": id, "command": command, "output": "ok", "created_at": start},
        "updated_at": end
    })
}

fn focused_element_id(tree: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let focus = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn node_by_label(tree: &str, label: &str) -> Option<Value> {
    let root: Value = serde_json::from_str(tree).ok()?;
    root.get("nodes")?
        .as_object()?
        .values()
        .find(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                == Some(label)
        })
        .cloned()
}

fn assert_cut_a11y_state(tree: &str, expected: &str, other: &str) {
    let node = node_by_label(tree, CUT_WORK_LABEL).expect("cut fold a11y node");
    let text = node.to_string();
    assert!(text.to_ascii_lowercase().contains("button"), "role: {text}");
    assert!(text.contains(&format!("\"{expected}\"")), "state: {text}");
    assert!(!text.contains(&format!("\"{other}\"")), "other: {text}");
}

fn tab_until_element(visual: &mut VisualTestContext, element_id: &str) {
    for _ in 0..TAB_LIMIT {
        let tree = support::a11y_tree(visual);
        if focused_element_id(&tree).as_deref() == Some(element_id) {
            return;
        }
        support::press(visual, "tab");
        draw(visual);
    }
    panic!("Tab did not reach {element_id}");
}

fn press_held(visual: &mut VisualTestContext, key: &'static str) {
    support::key_down(visual, key, true);
    support::key_up(visual, key);
    draw(visual);
}

fn assert_tab_order_around_cut_fold(visual: &mut VisualTestContext) {
    tab_until_element(visual, COPY_U1_ID);
    support::press(visual, "tab");
    draw(visual);
    assert_eq!(
        focused_element_id(&support::a11y_tree(visual)).as_deref(),
        Some(CUT_HEADER_ID)
    );
    support::press(visual, "tab");
    draw(visual);
    assert_eq!(
        focused_element_id(&support::a11y_tree(visual)).as_deref(),
        Some(COPY_U2_ID)
    );
    support::press(visual, "shift-tab");
    draw(visual);
    assert_eq!(
        focused_element_id(&support::a11y_tree(visual)).as_deref(),
        Some(CUT_HEADER_ID)
    );
}

fn assert_held_keys_keep_cut_fold_closed(visual: &mut VisualTestContext) {
    assert_cut_a11y_state(&support::a11y_tree(visual), STATE_CLOSED, STATE_OPEN);
    press_held(visual, "enter");
    assert!(visual.debug_bounds(CMD_C1_ROW_SELECTOR).is_none());
    press_held(visual, "space");
    assert!(visual.debug_bounds(CMD_C1_ROW_SELECTOR).is_none());
    assert_cut_a11y_state(&support::a11y_tree(visual), STATE_CLOSED, STATE_OPEN);
}

#[gpui::test]
fn b80_cut_work_fold_tab_order_a11y_held_keys_and_focus_recovery(cx: &mut TestAppContext) {
    let (window, mut visual) = open_window(cx);
    let route = Route::Thread {
        environment_id: ENV_ID.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    with_main(&mut visual, window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_catalog_data(catalog(), cx);
        view.apply_thread_data(Some(steered_thread(1, "running", None)), cx);
    });
    draw(&mut visual);
    assert_tab_order_around_cut_fold(&mut visual);
    assert_held_keys_keep_cut_fold_closed(&mut visual);

    support::press(&mut visual, "enter");
    draw(&mut visual);
    assert!(visual.debug_bounds(CMD_C1_ROW_SELECTOR).is_some());
    assert_cut_a11y_state(&support::a11y_tree(&mut visual), STATE_OPEN, STATE_CLOSED);
    support::press(&mut visual, "tab");
    draw(&mut visual);
    assert_eq!(
        focused_element_id(&support::a11y_tree(&mut visual)).as_deref(),
        Some(CMD_C1_HEADER_ID)
    );
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(steered_thread(2, "completed", Some(TIME_7))), cx);
    });
    draw(&mut visual);
    assert!(visual.debug_bounds(CMD_C1_ROW_SELECTOR).is_none());
    assert!(
        support::composer::composer_focused(&mut visual, window),
        "focus must recover to composer when a fold closes over the focused row"
    );
}
