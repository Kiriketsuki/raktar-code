//! The open list of the composer chooser. Spec 10 B91.

mod support;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::chooser_texts;
use serde_json::{Value, json};
use support::agent::*;
use support::composer::*;

const ROW_COUNT: usize = 40;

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

fn tool_projection() -> Value {
    let items = (1..=ROW_COUNT)
        .map(|index| {
            json!({
                "item_id": format!("c{index}"),
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": index,
                "type": "command",
                "status": "completed",
                "body": {"title": "Run tests", "output": "ok"},
                "updated_at": "2026-12-23T18:00:00Z"
            })
        })
        .collect::<Vec<_>>();
    json!({
        "thread": {"thread_id": THREAD_ID, "provider": "local", "model": "m0",
            "permission_mode": "unrestricted"},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "completed"}],
        "items": Value::Array(items),
        "position": 1
    })
}

/// The tool row of the timeline that lies behind one point.
fn row_behind(
    visual: &mut VisualTestContext,
    at: gpui::Point<Pixels>,
) -> (usize, &'static str, Bounds<Pixels>) {
    (1..=ROW_COUNT)
        .find_map(|index| {
            let selector: &'static str =
                Box::leak(format!("timeline-tool-row-c{index}").into_boxed_str());
            let bounds = visual.debug_bounds(selector)?;
            bounds.contains(&at).then_some((index, selector, bounds))
        })
        .expect("a row behind the list")
}

fn open_list_over_rows(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, tool_projection());
    apply_environment(&mut visual, window, agent_environment("ready", 12));
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    (dir, window, visual)
}

#[gpui::test]
fn g1_press_on_a_model_does_not_reach_the_row_behind(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_list_over_rows(cx, "list-press");
    let model = visual.debug_bounds("chooser-model-1").expect("model row");
    let (index, _, _) = row_behind(&mut visual, model.center());
    click_at(&mut visual, model.center());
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
    let model = visual.debug_bounds("chooser-model-1").expect("model row");
    let at = model.center();
    let (_, selector, before) = row_behind(&mut visual, at);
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
