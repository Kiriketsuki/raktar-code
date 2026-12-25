//! The place of the agent notice under the top bar. Spec 10 B81 and 13 B47.

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ThreadRow};
use raktar_app::chooser_texts::AGENT_NOTICE_CLOSE_ID;
use raktar_app::draft_model::draft_composer_top;
use raktar_app::local_state::Draft;
use raktar_app::route_view::{Route, ThreadData, ThreadFailure};
use raktar_app::run_failure_texts;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::texts;
use raktar_app::theme::{CONTENT_GAP, TOP_BAR_HEIGHT};
use raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
use raktar_app::work_panel_view::WORK_PANEL_HEADER_ID;
use raktar_client::ThreadPhase;
use serde_json::{Value, json};
use support::agent::*;
use support::composer::*;

const NOTICE: &str = "agent-notice";
const RUN_NOTICE: &str = "run-failure-notice";
const DRAFT_ID: &str = "draft-1";
const ROW_COUNT: usize = 40;
const PLACE_TOLERANCE: f32 = 1.0;
const AGENT_LABEL: &str = "Local agent";
const AGENT_MESSAGE: &str = "bad path";
const AGENT_ARIA: &str = "Local agent: bad path";
const FAILURE_CAUSE: &str = "server error";

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        support::draw(visual);
    }
}

fn items() -> Value {
    let rows = (1..=ROW_COUNT)
        .map(|index| {
            let mut item = user_item(&format!("m{index}"), &format!("row {index}"));
            item["ordinal"] = json!(index);
            item
        })
        .collect::<Vec<_>>();
    json!({"runs": [], "items": Value::Array(rows)})
}

fn row_selectors() -> Vec<&'static str> {
    (1..=ROW_COUNT)
        .map(|index| &*Box::leak(format!("timeline-row-m{index}").into_boxed_str()))
        .collect()
}

/// The highest row that stays clear of both notices.
fn marked_row(visual: &mut VisualTestContext) -> (&'static str, Bounds<Pixels>) {
    row_selectors()
        .into_iter()
        .filter_map(|selector| {
            visual
                .debug_bounds(selector)
                .map(|bounds| (selector, bounds))
        })
        .filter(|(_, bounds)| bounds.origin.y.as_f32() > 250.0)
        .min_by(|left, right| {
            left.1
                .origin
                .y
                .as_f32()
                .total_cmp(&right.1.origin.y.as_f32())
        })
        .expect("visible row")
}

fn assert_row_stays(visual: &mut VisualTestContext, row: (&'static str, Bounds<Pixels>)) {
    let now = visual.debug_bounds(row.0).expect("marked row");
    assert!(
        (now.origin.y.as_f32() - row.1.origin.y.as_f32()).abs() < 0.5,
        "row moved: before={:?} now={now:?}",
        row.1
    );
}

fn scroll_up(visual: &mut VisualTestContext) {
    let at = point(px(600.0), px(400.0));
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, 20.0)),
        ..Default::default()
    });
    draw_settled(visual);
}

fn open_reader(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, items());
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    scroll_up(&mut visual);
    assert!(visual.debug_bounds("timeline-scroll-to-end").is_some());
    (dir, window, visual)
}

fn failed_catalog() -> CatalogData {
    let mut data = live_catalog(&[THREAD_ID, OTHER_THREAD_ID]);
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    thread.presented_run = Some(PresentedRunRow {
        run_id: "r1".to_string(),
        status: "failed".to_string(),
        ..PresentedRunRow::default()
    });
    data.threads = vec![
        thread,
        ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other"),
    ]
    .into();
    data
}

fn apply_catalog_now(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx)
    });
}

#[gpui::test]
fn w2_agent_notice_comes_and_goes_and_the_reader_stays(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-place");
    let row = marked_row(&mut visual);
    apply_environment(&mut visual, window, agent_environment("error", 2));
    let notice = visual.debug_bounds(NOTICE).expect("agent notice");
    let sidebar = visual.debug_bounds("sidebar-panel").expect("sidebar");
    assert!(notice.origin.x >= sidebar.right() - px(0.5));
    assert!(notice.origin.y.as_f32() >= TOP_BAR_HEIGHT);
    let first = visual.debug_bounds(row.0).expect("row with notice");
    assert!(notice.bottom() <= first.origin.y + px(0.5));
    assert_row_stays(&mut visual, row);
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    assert!(visual.debug_bounds(NOTICE).is_none());
    assert_row_stays(&mut visual, row);
}

#[gpui::test]
fn w2_two_notices_then_one_goes_and_the_reader_stays(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-place-two");
    let row = marked_row(&mut visual);
    apply_environment_now(&mut visual, window, agent_environment("error", 2));
    apply_catalog_now(&mut visual, window, failed_catalog());
    draw_settled(&mut visual);
    let failed = visual.debug_bounds(RUN_NOTICE).expect("run notice");
    let agent = visual.debug_bounds(NOTICE).expect("agent notice");
    assert!(failed.bottom().as_f32() <= agent.origin.y.as_f32() + 0.5);
    assert_row_stays(&mut visual, row);
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    assert!(visual.debug_bounds(RUN_NOTICE).is_some());
    assert_row_stays(&mut visual, row);
}

#[gpui::test]
fn w2_two_updates_in_the_other_order_keep_the_reader(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-place-order");
    let row = marked_row(&mut visual);
    apply_catalog_now(&mut visual, window, failed_catalog());
    apply_environment_now(&mut visual, window, agent_environment("error", 2));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(NOTICE).is_some());
    assert_row_stays(&mut visual, row);
}

#[gpui::test]
fn w2_visits_to_another_thread_keep_the_row(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-place-visit");
    apply_environment(&mut visual, window, agent_environment("error", 2));
    let row = marked_row(&mut visual);
    for _ in 0..3 {
        open_thread(&mut visual, window, OTHER_THREAD_ID, items());
        open_thread(&mut visual, window, THREAD_ID, items());
        draw_settled(&mut visual);
        assert_row_stays(&mut visual, row);
    }
}

#[gpui::test]
fn w2_new_thread_gets_a_press_while_the_notice_shows(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-place-new");
    apply_environment(&mut visual, window, agent_environment("error", 2));
    let button = visual
        .debug_bounds(SIDEBAR_NEW_THREAD_ID)
        .expect("new thread");
    visual.simulate_click(button.center(), Modifiers::none());
    draw_settled(&mut visual);
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    assert!(matches!(route, Route::Draft { .. }), "{route:?}");
}

fn open_draft_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |dir| {
        let draft = Draft {
            draft_id: DRAFT_ID.to_string(),
            environment_id: ENVIRONMENT_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            created_at_ms: 1,
            text: "hello".to_string(),
            configured_provider: None,
            model: None,
            permission_mode: None,
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        };
        FileStateStore::new(dir.path())
            .save_drafts(&BTreeMap::from([(DRAFT_ID.to_string(), draft)]))
            .expect("save drafts");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    apply_environment(&mut visual, window, agent_environment("warning", 60));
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
    (dir, window, visual)
}

#[gpui::test]
fn w2_draft_places_composer_and_list_below_the_notice(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_draft_window(cx, "agent-place-draft");
    let window_height = visual.update(|window, _| window.viewport_size().height.as_f32());
    let notice = visual.debug_bounds(NOTICE).expect("agent notice");
    let block = visual
        .debug_bounds("draft-composer-block")
        .expect("composer block");
    let column = notice.size.height.as_f32();
    let expected = draft_composer_top(
        window_height - TOP_BAR_HEIGHT - column,
        window_height,
        block.size.height.as_f32(),
    );
    assert!((block.origin.y.as_f32() - notice.bottom().as_f32() - expected).abs() < 0.5);
    let control = visual
        .debug_bounds("composer-chooser")
        .expect("chooser control");
    visual.simulate_click(control.center(), Modifiers::none());
    draw_settled(&mut visual);
    let list = visual.debug_bounds("chooser-model-list").expect("list");
    let field = visual.debug_bounds("draft-composer").expect("field");
    assert!(list.bottom().as_f32() <= field.origin.y.as_f32() - CONTENT_GAP + 1.0);
    assert!(list.origin.y.as_f32() >= TOP_BAR_HEIGHT - 1.0);
}

fn connect_and_open_thread_route(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    status: &str,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(visual);
    apply_environment(visual, window, agent_environment(status, 2));
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    draw_settled(visual);
}

fn failed_thread_data(thread_id: &str, cause: &str) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: thread_id.to_string(),
        revision: 1,
        phase: ThreadPhase::Synchronizing,
        has_projection: false,
        failure: Some(ThreadFailure {
            cause: cause.to_string(),
        }),
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn assert_notice_under_top_bar(visual: &mut VisualTestContext) {
    let notice = visual.debug_bounds(NOTICE).expect("agent notice");
    let sidebar = visual.debug_bounds("sidebar-panel").expect("sidebar");
    assert!(
        notice.origin.x >= sidebar.right() - px(PLACE_TOLERANCE),
        "notice left moved: notice={notice:?} sidebar={sidebar:?}"
    );
    assert!(
        (notice.origin.y.as_f32() - TOP_BAR_HEIGHT).abs() <= PLACE_TOLERANCE,
        "notice top moved: notice={notice:?} top_bar={TOP_BAR_HEIGHT}"
    );
}

fn assert_single_agent_notice(tree: &str) {
    assert!(
        tree.contains(AGENT_LABEL),
        "agent name missing from tree: {tree}"
    );
    assert!(
        tree.contains(AGENT_MESSAGE),
        "agent message missing from tree: {tree}"
    );
    assert_eq!(
        tree.matches(AGENT_ARIA).count(),
        1,
        "expected one agent notice label in tree: {tree}"
    );
    assert_eq!(
        tree.matches("\"role\": \"Alert\"").count(),
        1,
        "expected one alert role in tree: {tree}"
    );
}

#[gpui::test]
fn w2_loading_thread_shows_agent_notice_under_top_bar_once(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "agent-place-loading", |_| {});
    connect_and_open_thread_route(&mut visual, window, "error");
    assert_notice_under_top_bar(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains(texts::ROUTE_LOADING_TEXT),
        "loading text missing from tree: {tree}"
    );
    assert_single_agent_notice(&tree);

    apply_catalog_now(
        &mut visual,
        window,
        live_catalog(&[THREAD_ID, OTHER_THREAD_ID]),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, items())), cx);
    });
    draw_settled(&mut visual);
    let notice = visual.debug_bounds(NOTICE).expect("ready agent notice");
    let sidebar = visual.debug_bounds("sidebar-panel").expect("sidebar");
    let header = visual
        .debug_bounds(WORK_PANEL_HEADER_ID)
        .expect("work panel header");
    assert!(
        notice.origin.x >= sidebar.right() - px(PLACE_TOLERANCE),
        "ready notice left moved: notice={notice:?} sidebar={sidebar:?}"
    );
    assert!(
        (notice.origin.y.as_f32() - header.bottom().as_f32()).abs() <= PLACE_TOLERANCE,
        "ready notice top moved: notice={notice:?} header={header:?}"
    );
    let ready_tree = support::a11y_tree(&mut visual);
    assert_single_agent_notice(&ready_tree);
}

#[gpui::test]
fn w2_failed_thread_shows_agent_notice_under_top_bar_once_and_closes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "agent-place-failed", |_| {});
    connect_and_open_thread_route(&mut visual, window, "warning");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(failed_thread_data(THREAD_ID, FAILURE_CAUSE)), cx);
    });
    draw_settled(&mut visual);
    assert_notice_under_top_bar(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains(texts::THREAD_LOAD_FAILED_HEADING),
        "failure heading missing from tree: {tree}"
    );
    assert!(
        tree.contains(FAILURE_CAUSE),
        "failure cause missing from tree: {tree}"
    );
    assert_single_agent_notice(&tree);

    let close = visual
        .debug_bounds(AGENT_NOTICE_CLOSE_ID)
        .expect("agent notice close");
    visual.simulate_click(close.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(NOTICE).is_none());
}

fn failed_items_projection() -> Value {
    let mut rows = (1..=ROW_COUNT)
        .map(|index| {
            let mut item = user_item(&format!("m{index}"), &format!("row {index}"));
            item["ordinal"] = json!(index);
            item
        })
        .collect::<Vec<_>>();
    rows.push(json!({
        "item_id": "error-1",
        "thread_id": THREAD_ID,
        "run_id": "r1",
        "ordinal": ROW_COUNT + 1,
        "type": "error",
        "status": "failed",
        "body": {"tag": "transport-closed", "message": "the connection closed"},
        "updated_at": "2026-12-23T18:00:00Z"
    }));
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan", "status": "failed"},
        "runs": [{
            "run_id": "r1",
            "thread_id": THREAD_ID,
            "ordinal": 1,
            "user_message_id": "u1",
            "status": "failed",
            "provider": "local",
            "model": "m0",
            "requested_at": "2026-12-23T18:00:00Z"
        }],
        "items": Value::Array(rows)
    })
}

fn open_route_without_data(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    draw_settled(visual);
}

fn assert_row_within_pixel(
    visual: &mut VisualTestContext,
    row: (&'static str, Bounds<Pixels>),
    context: &str,
) {
    let after = visual.debug_bounds(row.0).expect("restored row");
    assert!(
        (after.origin.y.as_f32() - row.1.origin.y.as_f32()).abs() <= PLACE_TOLERANCE,
        "{context}: selector={} before={:?} after={after:?}",
        row.0,
        row.1
    );
}

#[gpui::test]
fn v1_loading_draw_does_not_shift_restored_reader_place(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_reader(cx, "agent-v1-loading-place");
    apply_environment_now(&mut visual, window, agent_environment("error", 2));
    apply_catalog_now(&mut visual, window, failed_catalog());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, failed_items_projection())), cx);
    });
    draw_settled(&mut visual);
    let row = marked_row(&mut visual);
    open_route_without_data(&mut visual, window, OTHER_THREAD_ID);
    apply_catalog_now(&mut visual, window, CatalogData::default());
    open_route_without_data(&mut visual, window, THREAD_ID);
    let loading_tree = support::a11y_tree(&mut visual);
    assert!(
        loading_tree.contains(texts::ROUTE_LOADING_TEXT),
        "loading text missing: {loading_tree}"
    );
    let loading_run_height = visual
        .debug_bounds(RUN_NOTICE)
        .map_or(0.0, |bounds| bounds.size.height.as_f32());
    let loading_agent = visual.debug_bounds(NOTICE).expect("agent notice loading");
    apply_catalog_now(&mut visual, window, failed_catalog());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, failed_items_projection())), cx);
    });
    draw_settled(&mut visual);
    let ready_run = visual.debug_bounds(RUN_NOTICE).expect("run notice ready");
    let ready_run_height = ready_run.size.height.as_f32();
    assert!(
        (ready_run_height - loading_run_height).abs() > PLACE_TOLERANCE,
        "run failure notice height must change: before={loading_run_height} after={ready_run_height}"
    );
    let context = format!(
        "after loading draw (agent={loading_agent:?}, run_before={loading_run_height}, run_after={ready_run_height})"
    );
    assert_row_within_pixel(&mut visual, row, &context);
    let close = visual
        .debug_bounds("run-failure-notice-close")
        .expect("run failure close");
    visual.simulate_click(close.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(RUN_NOTICE).is_none());
    assert_row_within_pixel(&mut visual, row, "after closing run failure notice");
}

#[gpui::test]
fn v2_failed_load_shows_only_agent_notice_and_run_notice_comes_with_data(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "agent-v2-failed-load", |_| {});
    connect_and_open_thread_route(&mut visual, window, "error");
    assert!(visual.debug_bounds(NOTICE).is_some());
    assert!(visual.debug_bounds(RUN_NOTICE).is_none());
    apply_catalog_now(&mut visual, window, failed_catalog());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(failed_thread_data(THREAD_ID, FAILURE_CAUSE)), cx);
    });
    draw_settled(&mut visual);
    assert_notice_under_top_bar(&mut visual);
    assert!(visual.debug_bounds(RUN_NOTICE).is_none());
    let failed_tree = support::a11y_tree(&mut visual);
    assert!(
        failed_tree.contains(texts::THREAD_LOAD_FAILED_HEADING),
        "failure heading missing: {failed_tree}"
    );
    assert!(
        !failed_tree.contains(run_failure_texts::NO_REASON_TEXT),
        "run failure notice showed on failed load: {failed_tree}"
    );
    assert_single_agent_notice(&failed_tree);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, failed_items_projection())), cx);
    });
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(RUN_NOTICE).is_some());
    assert!(visual.debug_bounds(NOTICE).is_some());
    let ready_tree = support::a11y_tree(&mut visual);
    assert!(
        ready_tree.contains("the connection closed"),
        "run failure reason missing after data: {ready_tree}"
    );
}
