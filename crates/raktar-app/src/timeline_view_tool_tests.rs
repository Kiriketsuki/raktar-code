use super::tests::{
    draw, entries_until, message, open_view, press_key, set_thread, thread_data, tool_item,
};
use super::*;
use crate::timeline_folds::FoldKind;
use gpui::{
    ListOffset, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use serde_json::{Value, json};

#[gpui::test]
fn b16_b17_a6_tool_row_keyboard_toggles_detail_and_box_has_its_limit(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let output = "line\n".repeat(40);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "Run tests", "output": output}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    let handle = view.read_with(cx, |view, _| {
        view.focus.borrow().get("tool:c1").cloned().expect("focus")
    });
    assert!(view.read_with(cx, |view, _| view.model.tool_detail("c1").is_none()));
    cx.update(|window, cx| window.focus(&handle, cx));
    draw(cx);
    press_key(cx, "enter");
    assert!(view.read_with(cx, |view, _| view.model.is_row_open("c1")));
    let bounds = cx
        .debug_bounds("timeline-tool-detail-c1")
        .expect("detail box");
    assert!(bounds.size.height.as_f32() <= 161.0);
    assert!(view.read_with(cx, |view, _| view.model.tool_detail("c1").is_some()));
    press_key(cx, "space");
    assert!(!view.read_with(cx, |view, _| view.model.is_row_open("c1")));
    assert!(cx.debug_bounds("timeline-tool-detail-c1").is_none());
}

#[gpui::test]
fn b17_b178_a6_closed_row_copies_no_output_and_open_row_builds_detail(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let output = "x".repeat(200_000);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    crate::timeline_rows::reset_copied_text_bytes();
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    assert!(crate::timeline_rows::copied_text_bytes() > 0);
}

#[gpui::test]
fn b17_a6_row_opening_above_reading_place_keeps_the_text_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let mut items = vec![tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    )];
    for index in 2..=30u64 {
        items.push(message(
            &format!("u{index}"),
            "user",
            index,
            "completed",
            "row\ntext",
            "t",
        ));
    }
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            items,
        ),
    );
    entries_until(&view, cx, 30);
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 5,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(cx);
    let before = cx.debug_bounds("timeline-row-u6").expect("u6 before");
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let after = cx.debug_bounds("timeline-row-u6").expect("u6 after");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    assert!(moved.abs() < 0.5);
    assert!(!view.read_with(cx, |view, _| view.model.follow().is_following()));
}

#[gpui::test]
fn b17_a6_open_row_height_counts_for_follow(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let distance = view.read_with(cx, |view, _| {
        crate::timeline_view_parts::distance_from_end(&view.list, view.entry_count)
    });
    assert!(distance <= crate::timeline_follow::END_BAND + 1.0);
    assert!(view.read_with(cx, |view, _| view.model.follow().is_following()));
}

#[gpui::test]
fn b21_a6_status_timer_ticks_only_while_status_row_shows(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let running = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": "2026-01-15T17:00:00Z"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    set_thread(&view, cx, "t1", running);
    assert!(view.read_with(cx, |view, _| view.tool_views.timer_active));
    let before = view.read_with(cx, |view, _| view.tool_views.ticks);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    let after = view.read_with(cx, |view, _| view.tool_views.ticks);
    assert_eq!(after, before + 1);
    let ended = thread_data(
        "t1",
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    set_thread(&view, cx, "t1", ended);
    assert!(!view.read_with(cx, |view, _| view.tool_views.timer_active));
    let stopped = view.read_with(cx, |view, _| view.tool_views.ticks);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.tool_views.ticks), stopped);
}

#[gpui::test]
fn b14_b17_a6_reasoning_row_opens_its_markdown_detail(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item("r1", "reasoning", "completed", json!({"text": "**bold**"}));
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("r1", cx));
    draw(cx);
    assert!(view.read_with(cx, |view, _| {
        view.tool_views.reasoning.contains_key("r1")
    }));
    assert!(cx.debug_bounds("timeline-tool-detail-r1").is_some());
}

#[gpui::test]
fn g1_open_detail_height_comes_from_the_cache_on_a_second_drawing(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": "line\n".repeat(40)}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    crate::timeline_row_view::reset_measure_count();
    draw(cx);
    assert_eq!(crate::timeline_row_view::measure_count(), 0);
}

#[gpui::test]
fn b65_f1_open_file_change_with_256_paths_caches_parses_and_measures(cx: &mut TestAppContext) {
    const MAX_CHANGED_FILES: usize = 256;
    const EARLY_STOP_MEASURE_LIMIT: usize = 32;
    let (view, cx) = open_view(cx);
    let paths: Vec<String> = (0..MAX_CHANGED_FILES)
        .map(|index| format!("src/module_{index:03}/file_{index:03}.rs"))
        .collect();
    let item = tool_item(
        "fc-256",
        "file_change",
        "completed",
        json!({"title": "Update 256 files", "changed_files": paths}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("fc-256", cx));
    crate::approval_text::reset_parse_count();
    crate::timeline_row_view::reset_measure_count();
    draw(cx);
    assert_eq!(crate::approval_text::parse_count(), MAX_CHANGED_FILES);
    let first_measures = crate::timeline_row_view::measure_count();
    assert!(first_measures > 2);
    assert!(first_measures < EARLY_STOP_MEASURE_LIMIT);
    assert_eq!(
        view.read_with(cx, |view, _| view.tool_views.diff_controls.borrow().len()),
        1
    );
    crate::approval_text::reset_parse_count();
    crate::timeline_row_view::reset_measure_count();
    draw(cx);
    assert_eq!(crate::approval_text::parse_count(), 0);
    assert_eq!(crate::timeline_row_view::measure_count(), 0);
    view.update(cx, |view, cx| view.toggle_tool_row("fc-256", cx));
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.tool_views.diff_controls.borrow().len()),
        0
    );
}

#[gpui::test]
fn g2_status_tick_uses_the_app_clock_not_a_fixed_step(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let started = "2026-01-15T17:00:00Z";
    let data = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": started})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(
            1_768_496_412,
        ));
    });
    set_thread(&view, cx, "t1", data);
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(
            1_768_496_417,
        ));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    let label = view.read_with(cx, |view, _| {
        view.model
            .rows()
            .iter()
            .find_map(|row| match row {
                TimelineRow::Tool(tool) if tool.kind == crate::tool_rows::ToolRowKind::Status => {
                    Some(tool.label.clone())
                }
                _ => None,
            })
            .expect("status row")
    });
    assert_eq!(label, "Working for 17s");
    cx.simulate_accessibility_activation();
    draw(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Working for 17s"));
    let present = view.read_with(cx, |view, _| view.model.present().unix_seconds());
    assert_eq!(present, 1_768_496_417);
}

#[gpui::test]
fn b21_h7_start_label_shows_after_the_one_second_wait(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let base = 1_768_496_400;
    let data = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "starting",
            "requested_at": "2026-01-15T17:00:00Z"})],
        vec![message("u1", "user", 1, "completed", "hi", "t")],
    );
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base));
    });
    set_thread(&view, cx, "t1", data);
    let thinking_label = |view: &Entity<TimelineView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.model
                .rows()
                .iter()
                .find_map(|row| match row {
                    TimelineRow::Tool(tool)
                        if tool.kind == crate::tool_rows::ToolRowKind::Thinking =>
                    {
                        Some(tool.label.clone())
                    }
                    _ => None,
                })
                .expect("thinking row")
        })
    };
    assert_eq!(thinking_label(&view, cx), "The agent is working");
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base + 1));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(thinking_label(&view, cx), "Starting the agent");
    cx.simulate_accessibility_activation();
    draw(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Starting the agent"));
}

fn running_first_run() -> ThreadData {
    thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": "2026-01-15T17:00:00Z"})],
        vec![
            message("u1", "user", 1, "completed", "one", "t"),
            tool_item("c1", "command", "running", json!({"title": "cmd"})),
        ],
    )
}

#[gpui::test]
fn b21_tick_remeasures_only_status_row_and_skips_unchanged(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let base = 1_768_496_400;
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base));
    });
    set_thread(&view, cx, "t1", running_first_run());
    let status_index = view.read_with(cx, |view, _| {
        *view.row_positions.get("run-status:r1").expect("status pos")
    });
    let status_range = view.read_with(cx, |view, _| view.entry_ranges[status_index].clone());
    view.update(cx, |view, _| view.remeasure_log.borrow_mut().clear());
    let syncs_before = view.read_with(cx, |view, _| view.full_sync_count);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.remeasure_log.borrow().is_empty()));
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base + 3));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.full_sync_count),
        syncs_before
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.remeasure_log.borrow().clone()),
        vec![(status_range.start, status_range.end)]
    );
}

#[gpui::test]
fn b21_run_switch_between_draws_keeps_single_timer(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let base = 1_768_496_400;
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base));
    });
    set_thread(&view, cx, "t1", running_first_run());
    let ended = thread_data(
        "t1",
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed"})],
        vec![message("u1", "user", 1, "completed", "one", "t")],
    );
    let run2 = thread_data(
        "t1",
        3,
        vec![
            json!({"run_id": "r1", "ordinal": 1, "status": "completed"}),
            json!({"run_id": "r2", "ordinal": 2, "status": "running",
                "started_at": "2026-01-15T17:00:03Z"}),
        ],
        vec![
            message("u1", "user", 1, "completed", "one", "t"),
            json!({"item_id": "u2", "thread_id": "t1", "run_id": "r2", "ordinal": 2,
                "type": "message", "status": "completed",
                "body": {"role": "user", "maker": "user", "text": "two", "created_at": "t"},
                "updated_at": "t"}),
        ],
    );
    view.update(cx, |view, cx| {
        view.apply_thread_data(Some(ended), cx);
        view.apply_thread_data(Some(run2), cx);
    });
    draw(cx);
    let ticks_before = view.read_with(cx, |view, _| view.tool_views.ticks);
    view.update(cx, |view, _| {
        view.test_present = Some(crate::local_time::PresentTime::from_unix_seconds(base + 7));
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.tool_views.ticks),
        ticks_before + 1
    );
    cx.simulate_accessibility_activation();
    draw(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Working for 4s"));
}

#[gpui::test]
fn g8_long_detail_shows_its_last_line_after_a_scroll(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let mut output: String = (0..300).map(|line| format!("line {line}\n")).collect();
    output.push_str("last line");
    let item = tool_item(
        "c1",
        "command",
        "completed",
        json!({"title": "cmd", "output": output}),
    );
    set_thread(
        &view,
        cx,
        "t1",
        thread_data(
            "t1",
            1,
            vec![json!({"run_id": "r1", "ordinal": 1, "status": "running"})],
            vec![item],
        ),
    );
    view.update(cx, |view, cx| view.toggle_tool_row("c1", cx));
    draw(cx);
    let box_before = cx.debug_bounds("timeline-tool-detail-c1").expect("box");
    let text_before = cx
        .debug_bounds("timeline-tool-detail-text-c1")
        .expect("text");
    assert!(box_before.size.height.as_f32() <= 161.0);
    let content_height = text_before.size.height.as_f32();
    assert!(content_height > box_before.size.height.as_f32() * 20.0);
    let inside = point(box_before.left() + px(20.0), box_before.top() + px(20.0));
    cx.simulate_mouse_move(inside, None::<gpui::MouseButton>, Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: inside,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-content_height * 10.0))),
        ..Default::default()
    });
    draw(cx);
    let handle = view.read_with(cx, |view, _| {
        view.tool_views.scroll.borrow().get("c1").cloned()
    });
    let handle = handle.expect("scroll handle");
    let offset = handle.offset();
    assert!(offset.y <= px(0.0));
    assert!(offset.y < px(0.0));
    assert!(
        (offset.y.as_f32() + handle.max_offset().y.as_f32()).abs() < 1.0,
        "offset {:?} max {:?}",
        offset.y,
        handle.max_offset().y
    );
    let box_after = cx.debug_bounds("timeline-tool-detail-c1").expect("box");
    let text_after = cx
        .debug_bounds("timeline-tool-detail-text-c1")
        .expect("text");
    assert!(text_after.bottom().as_f32() <= box_after.bottom().as_f32() + 1.0);
    assert!(text_after.bottom().as_f32() >= box_after.bottom().as_f32() - 24.0);
}

#[gpui::test]
fn h5_status_row_removal_keeps_the_reading_place(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    let items: Vec<Value> = (1..=30u64)
        .map(|index| {
            message(
                &format!("u{index}"),
                "user",
                index,
                "completed",
                "row\ntext",
                "t",
            )
        })
        .collect();
    let running = thread_data(
        "t1",
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "user_message_id": "u1"})],
        items.clone(),
    );
    set_thread(&view, cx, "t1", running);
    entries_until(&view, cx, 32);
    view.update(cx, |view, cx| {
        view.model.person_scrolled(200.0);
        view.list.scroll_to(ListOffset {
            item_ix: 6,
            offset_in_item: px(0.0),
        });
        cx.notify();
    });
    draw(cx);
    let before = cx.debug_bounds("timeline-row-u6").expect("u6 before");
    let ended = thread_data(
        "t1",
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "completed",
            "user_message_id": "u1"})],
        items,
    );
    set_thread(&view, cx, "t1", ended);
    let after = cx.debug_bounds("timeline-row-u6").expect("u6 after");
    let moved = before.origin.y.as_f32() - after.origin.y.as_f32();
    assert!(moved.abs() < 0.5, "u6 moved by {moved}");
}

fn fold_run(cx: &mut TestAppContext) -> (Entity<TimelineView>, &mut VisualTestContext, String) {
    let (view, cx) = open_view(cx);
    let data = thread_data(
        "t1",
        1,
        vec![json!({
            "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
            "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:12Z"
        })],
        vec![
            message("u1", "user", 1, "completed", "start", "t"),
            tool_item("c1", "command", "completed", json!({"title": "one"})),
            message("a1", "assistant", 3, "completed", "done", "t"),
        ],
    );
    set_thread(&view, cx, "t1", data);
    let key = view.read_with(cx, |view, _| {
        view.model
            .rows()
            .iter()
            .find_map(|row| match row {
                TimelineRow::Fold(fold) if fold.kind == FoldKind::Run => Some(fold.item_id.clone()),
                _ => None,
            })
            .expect("run fold")
    });
    (view, cx, key)
}

#[gpui::test]
fn b18_b20_fold_control_has_a_name_keyboard_and_keeps_focus(cx: &mut TestAppContext) {
    let (view, cx, key) = fold_run(cx);
    let focus_key = format!("fold:{key}");
    let handle = view.read_with(cx, |view, _| {
        view.focus.borrow().get(&focus_key).cloned().expect("focus")
    });
    cx.update(|window, cx| window.focus(&handle, cx));
    draw(cx);
    cx.simulate_accessibility_activation();
    draw(cx);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default();
    assert!(tree.contains("Run ended after 12s"));
    press_key(cx, "enter");
    assert!(view.read_with(cx, |view, _| view.model.is_fold_open(&key)));
    assert!(view.read_with(cx, |view, _| view.row_positions.contains_key("c1")));
    assert!(view.read_with(cx, |view, _| view.focus.borrow().get(&focus_key).is_some()));
    press_key(cx, "space");
    assert!(!view.read_with(cx, |view, _| view.model.is_fold_open(&key)));
    assert!(!view.read_with(cx, |view, _| view.row_positions.contains_key("c1")));
    assert!(view.read_with(cx, |view, _| view.focus.borrow().get(&focus_key).is_some()));
}

fn long_fold_data() -> ThreadData {
    let mut items = vec![message("u1", "user", 1, "completed", "start", "t")];
    for index in 1..=60_u64 {
        items.push(json!({
            "item_id": format!("c{index}"), "thread_id": "t1", "run_id": "r1",
            "ordinal": index + 1, "type": "command", "status": "completed",
            "body": {"title": format!("command {index}")}, "updated_at": "t"
        }));
    }
    items.push(message("a1", "assistant", 62, "completed", "answer", "t"));
    for index in 1..=40_u64 {
        items.push(json!({
            "item_id": format!("n{index}"), "thread_id": "t1", "run_id": "r1",
            "ordinal": 62 + index, "type": "notice", "status": "completed",
            "body": {"text": format!("notice {index}")}, "updated_at": "t"
        }));
    }
    thread_data(
        "t1",
        1,
        vec![json!({
            "run_id": "r1", "ordinal": 1, "status": "completed", "user_message_id": "u1",
            "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:12Z"
        })],
        items,
    )
}

fn first_fold_key(
    view: &Entity<TimelineView>,
    cx: &mut VisualTestContext,
    kind: FoldKind,
) -> String {
    view.read_with(cx, |view, _| {
        view.model
            .rows()
            .iter()
            .find_map(|row| match row {
                TimelineRow::Fold(fold) if fold.kind == kind => Some(fold.item_id.clone()),
                _ => None,
            })
            .expect("fold row")
    })
}

fn toggle_fold_view(view: &Entity<TimelineView>, cx: &mut VisualTestContext, key: &str) {
    view.update(cx, |view, cx| {
        view.toggle_fold_key(key, cx);
    });
    draw(cx);
}

fn scroll_top(view: &Entity<TimelineView>, cx: &mut VisualTestContext, row: &str) -> String {
    assert!(view.update(cx, |view, cx| {
        view.model.person_scrolled(f32::INFINITY);
        let moved = view.test_scroll_to_row(row, 0);
        cx.notify();
        moved
    }));
    draw(cx);
    view.read_with(cx, |view, _| view.test_top_row())
        .expect("top row")
}
#[gpui::test]
fn b20_long_group_keeps_the_reading_place_above_inside_and_below(cx: &mut TestAppContext) {
    let (view, cx) = open_view(cx);
    set_thread(&view, cx, "t1", long_fold_data());
    let run_key = first_fold_key(&view, cx, FoldKind::Run);
    toggle_fold_view(&view, cx, &run_key);
    let group_key = first_fold_key(&view, cx, FoldKind::Group);
    assert_eq!(scroll_top(&view, cx, "u1"), "u1");
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(scroll_top(&view, cx, "u1"), "u1");
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(scroll_top(&view, cx, "u1"), "u1");
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(scroll_top(&view, cx, "c30"), "c30");
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(
        view.read_with(cx, |view, _| view.test_top_row()),
        Some(group_key.clone())
    );
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(
        view.read_with(cx, |view, _| view.test_top_row()),
        Some(group_key.clone())
    );
    assert_eq!(scroll_top(&view, cx, "n1"), "n1");
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(
        view.read_with(cx, |view, _| view.test_top_row()),
        Some("n1".to_string())
    );
    toggle_fold_view(&view, cx, &group_key);
    assert_eq!(
        view.read_with(cx, |view, _| view.test_top_row()),
        Some("n1".to_string())
    );
}
