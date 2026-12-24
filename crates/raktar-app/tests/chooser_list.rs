//! The open list of the composer chooser. Spec 10 B91.

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, size,
};
use raktar_app::chooser_texts;
use raktar_app::local_state::Draft;
use raktar_app::route_view::Route;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use serde_json::{Value, json};
use support::agent::*;
use support::composer::*;

const ROW_COUNT: usize = 40;
const MODEL_COUNT: usize = 12;

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        support::draw(visual);
    }
}

fn click_at(visual: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    visual.simulate_click(at, Modifiers::none());
    draw_settled(visual);
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    click_at(visual, bounds.center());
}

fn timeline_item(id: String, ordinal: usize, kind: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": ordinal,
        "type": kind,
        "status": "completed",
        "body": body,
        "updated_at": "2026-12-23T18:00:00Z"
    })
}

/// A run in work with a text between each two commands, so that no row folds.
/// Spec 11 B18 and B21.
fn tool_projection() -> Value {
    let items = (1..=ROW_COUNT)
        .flat_map(|index| {
            let command = json!({"title": "Run tests", "output": "ok"});
            let text = json!({"role": "assistant", "text": format!("note {index}")});
            [
                timeline_item(format!("c{index}"), 2 * index - 1, "command", command),
                timeline_item(format!("a{index}"), 2 * index, "message", text),
            ]
        })
        .collect::<Vec<_>>();
    json!({
        "thread": {"thread_id": THREAD_ID, "provider": "local", "model": "m0",
            "permission_mode": "unrestricted"},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
        "items": Value::Array(items),
        "position": 1
    })
}

/// The tool row of the timeline that lies behind one point.
fn row_at(
    visual: &mut VisualTestContext,
    at: gpui::Point<Pixels>,
) -> Option<(usize, &'static str, Bounds<Pixels>)> {
    (1..=ROW_COUNT).find_map(|index| {
        let selector: &'static str =
            Box::leak(format!("timeline-tool-row-c{index}").into_boxed_str());
        let bounds = visual.debug_bounds(selector)?;
        bounds.contains(&at).then_some((index, selector, bounds))
    })
}

/// The first locked model with a tool row behind its center, and that row.
/// A locked model has no press action of its own.
fn model_over_row(
    visual: &mut VisualTestContext,
) -> (gpui::Point<Pixels>, usize, &'static str, Bounds<Pixels>) {
    let list = visual
        .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
        .expect("list");
    (1..MODEL_COUNT)
        .find_map(|model| {
            let selector: &'static str =
                Box::leak(format!("chooser-model-{model}").into_boxed_str());
            let at = visual.debug_bounds(selector)?.center();
            if !list.contains(&at) {
                return None;
            }
            let (index, row, bounds) = row_at(visual, at)?;
            Some((at, index, row, bounds))
        })
        .expect("a model over a tool row")
}

fn open_list_over_rows(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, tool_projection());
    apply_environment(&mut visual, window, agent_environment("ready", MODEL_COUNT));
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    (dir, window, visual)
}

#[gpui::test]
fn g1_press_on_a_model_does_not_reach_the_row_behind(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_list_over_rows(cx, "list-press");
    let (at, index, _, _) = model_over_row(&mut visual);
    click_at(&mut visual, at);
    let detail: &'static str = Box::leak(format!("timeline-tool-detail-c{index}").into_boxed_str());
    assert!(visual.debug_bounds(detail).is_none());
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
}

#[gpui::test]
fn g1_wheel_over_the_list_does_not_move_the_timeline(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_list_over_rows(cx, "list-wheel");
    let (at, _, selector, before) = model_over_row(&mut visual);
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    draw_settled(&mut visual);
    let after = visual.debug_bounds(selector).expect("row after the wheel");
    assert!((after.origin.y - before.origin.y).abs() < px(0.5));
}

const DRAFT_ID: &str = "draft-1";

fn open_long_list(
    cx: &mut TestAppContext,
    name: &str,
    model: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let draft = Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: "hello".to_string(),
        configured_provider: Some("local".to_string()),
        model: Some(model.to_string()),
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        FileStateStore::new(dir.path())
            .save_drafts(&BTreeMap::from([(DRAFT_ID.to_string(), draft)]))
            .expect("save drafts");
    });
    visual.simulate_resize(size(px(1200.0), px(600.0)));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    apply_environment(&mut visual, window, agent_environment("ready", 60));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.to_string(),
            },
            window,
            cx,
        );
    });
    draw_settled(&mut visual);
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    (dir, window, visual)
}

const PLACE_TOLERANCE: f32 = 1.0;
const HEADER_SELECTOR: &str = "chooser-list-header";
const SELECTED_MARK_SELECTOR: &str = "chooser-model-selected";

fn is_within_bounds(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let tolerance = px(PLACE_TOLERANCE);
    inner.origin.y >= outer.origin.y - tolerance && inner.bottom() <= outer.bottom() + tolerance
}

fn assert_in_list(visual: &mut VisualTestContext, selector: &'static str) {
    let list = visual
        .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
        .expect("list");
    let row = visual.debug_bounds(selector).expect(selector);
    assert!(
        is_within_bounds(row, list),
        "{selector} outside of the list: row={row:?} list={list:?}"
    );
}

fn assert_not_in_list(visual: &mut VisualTestContext, selector: &'static str) {
    let list = visual
        .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
        .expect("list");
    if let Some(row) = visual.debug_bounds(selector) {
        assert!(
            !is_within_bounds(row, list),
            "{selector} inside of the list: row={row:?} list={list:?}"
        );
    }
}

fn assert_selected_row(visual: &mut VisualTestContext, selector: &'static str) {
    let row = visual.debug_bounds(selector).expect(selector);
    let mark = visual
        .debug_bounds(SELECTED_MARK_SELECTOR)
        .expect(SELECTED_MARK_SELECTOR);
    assert!(
        is_within_bounds(mark, row),
        "{SELECTED_MARK_SELECTOR} outside of {selector}: mark={mark:?} row={row:?}"
    );
}

#[gpui::test]
fn g2_end_and_home_scroll_to_the_marked_model(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_long_list(cx, "list-keys", "m0");
    support::press(&mut visual, "end");
    draw_settled(&mut visual);
    assert_in_list(&mut visual, "chooser-model-59");
    support::press(&mut visual, "home");
    draw_settled(&mut visual);
    assert_in_list(&mut visual, "chooser-model-0");
}

#[gpui::test]
fn g2_home_shows_the_header_and_first_model(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_long_list(cx, "list-home-header", "m0");
    support::press(&mut visual, "end");
    draw_settled(&mut visual);
    assert_in_list(&mut visual, "chooser-model-59");
    assert_not_in_list(&mut visual, HEADER_SELECTOR);
    support::press(&mut visual, "home");
    draw_settled(&mut visual);
    assert_in_list(&mut visual, HEADER_SELECTOR);
    assert_in_list(&mut visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    assert_in_list(&mut visual, "chooser-model-0");
    support::press(&mut visual, "down");
    draw_settled(&mut visual);
    assert_in_list(&mut visual, "chooser-model-1");
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none(),
        "list stayed open after enter"
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert_selected_row(&mut visual, "chooser-model-1");
}

#[gpui::test]
fn g2_list_opens_at_the_chosen_model(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_long_list(cx, "list-chosen", "m50");
    assert_in_list(&mut visual, "chooser-model-50");
}

#[gpui::test]
fn g3_promoting_draft_keeps_both_lists_closed(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_long_list(cx, "list-promoting", "m0");
    support::press(&mut visual, "escape");
    draw_settled(&mut visual);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());
}
