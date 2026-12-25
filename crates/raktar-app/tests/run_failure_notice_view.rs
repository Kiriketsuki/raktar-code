mod support;

use support::composer::*;

use std::sync::Arc;
use std::time::Duration;

use gpui::{Modifiers, TestAppContext};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::route_view::ThreadData;
use raktar_app::run_failure_texts as texts;
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

const RUN_ID: &str = "r1";

fn catalog(run_id: &str, status: &str) -> CatalogData {
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    thread.presented_run = Some(PresentedRunRow {
        run_id: run_id.to_string(),
        status: status.to_string(),
        ..PresentedRunRow::default()
    });
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![
            thread,
            ThreadRow::plain(OTHER_THREAD_ID, PROJECT_ID, "Other"),
        ]
        .into(),
    }
}

fn error_item(run_id: &str, tag: &str, message: &str) -> Value {
    json!({
        "item_id": format!("{run_id}-error"),
        "run_id": run_id,
        "type": "error",
        "status": "failed",
        "body": {"tag": tag, "message": message}
    })
}

fn projection(runs: Value, items: Value) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
        "runs": runs,
        "pending_requests": [],
        "items": items
    })
}

fn apply_catalog(
    visual: &mut gpui::VisualTestContext,
    window: gpui::AnyWindowHandle,
    data: CatalogData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx)
    });
    support::draw(visual);
}

fn apply_projection(
    visual: &mut gpui::VisualTestContext,
    window: gpui::AnyWindowHandle,
    value: Value,
) {
    let data = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 2,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(value)),
        item_overrides: None,
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx)
    });
    support::draw(visual);
}

fn open_thread(
    visual: &mut gpui::VisualTestContext,
    window: gpui::AnyWindowHandle,
    thread_id: &str,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
    });
    support::draw(visual);
}

fn open_failed_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, gpui::AnyWindowHandle, gpui::VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    open_thread(&mut visual, window, THREAD_ID);
    (dir, window, visual)
}

fn click_selector(visual: &mut gpui::VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn failed_projection(run_id: &str, tag: &str, message: &str) -> Value {
    projection(
        json!([{"run_id": run_id, "ordinal": 1, "status": "failed"}]),
        json!([error_item(run_id, tag, message)]),
    )
}

#[gpui::test]
fn b47_a15_reason_close_switch_new_failure_and_run_start(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_failed_window(cx, "failure-flow");
    assert!(support::a11y_tree(&mut visual).contains(texts::NO_REASON_TEXT));
    assert!(visual.debug_bounds(texts::COPY_ID).is_none());
    apply_projection(
        &mut visual,
        window,
        failed_projection(RUN_ID, "agent-error", "model refused"),
    );
    assert!(support::a11y_tree(&mut visual).contains("Agent error: model refused"));
    click_selector(&mut visual, texts::CLOSE_ID);
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
    open_thread(&mut visual, window, OTHER_THREAD_ID);
    open_thread(&mut visual, window, THREAD_ID);
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "queued"));
    apply_projection(
        &mut visual,
        window,
        projection(
            json!([
                {"run_id": RUN_ID, "ordinal": 1, "status": "failed"},
                {"run_id": "r2", "ordinal": 2, "status": "queued"}
            ]),
            json!([error_item(RUN_ID, "agent-error", "model refused")]),
        ),
    );
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
    apply_catalog(&mut visual, window, catalog("r2", "failed"));
    apply_projection(
        &mut visual,
        window,
        failed_projection("r2", "second", "failure two"),
    );
    assert!(support::a11y_tree(&mut visual).contains("Agent error: failure two"));
    apply_catalog(&mut visual, window, catalog("r3", "preparing"));
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
}

#[gpui::test]
fn b47_notice_follows_catalog_after_thread_data(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "failure-catalog-order", |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    open_thread(&mut visual, window, THREAD_ID);
    apply_projection(
        &mut visual,
        window,
        failed_projection(RUN_ID, "agent-error", "model refused"),
    );
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_some());
    assert!(support::a11y_tree(&mut visual).contains("Agent error: model refused"));
    apply_catalog(&mut visual, window, catalog("r2", "preparing"));
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
}

#[gpui::test]
fn b47_plain_copy_control_pictures_and_bounded_display(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_failed_window(cx, "failure-large");
    let reason = format!("first\u{0000}line\n{}", "x".repeat(100_000));
    apply_projection(
        &mut visual,
        window,
        failed_projection(RUN_ID, "agent-error", &reason),
    );
    support::draw(&mut visual);
    let notice = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.run_failure_notice().cloned()
    })
    .expect("notice");
    assert!(notice.display.chars().count() <= texts::DISPLAY_MAX_CHARS);
    assert!(notice.text.chars().count() > 100_000);
    let text_bounds = visual.debug_bounds(texts::TEXT_ID).expect("notice text");
    assert!(text_bounds.size.height.as_f32() <= 28.0);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains('\u{2400}'));
    assert!(tree.contains(texts::COPY_ARIA_LABEL));
    assert!(tree.contains(texts::CLOSE_ARIA_LABEL));
    click_selector(&mut visual, texts::COPY_ID);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copy");
    assert!(copied.starts_with("Agent error: first\u{2400}line "));
    assert!(!copied.starts_with("The run failed:"));
    assert!(copied.len() > 100_000);
}

#[gpui::test]
fn b47_notice_stays_in_thread_area_and_sidebar_does_not_jump(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "notice-thread-area", |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    apply_catalog(&mut visual, window, catalog(RUN_ID, "running"));
    open_thread(&mut visual, window, THREAD_ID);
    let sidebar_before = visual.debug_bounds("sidebar-panel").expect("sidebar panel");
    let row_before = visual.debug_bounds("thread-row:t1").expect("thread row");
    apply_catalog(&mut visual, window, catalog(RUN_ID, "failed"));
    support::draw(&mut visual);
    let sidebar_after = visual.debug_bounds("sidebar-panel").expect("sidebar panel");
    let row_after = visual.debug_bounds("thread-row:t1").expect("thread row");
    assert!((sidebar_after.origin.y.as_f32() - sidebar_before.origin.y.as_f32()).abs() < 0.5);
    assert!((row_after.origin.y.as_f32() - row_before.origin.y.as_f32()).abs() < 0.5);
    let notice = visual
        .debug_bounds(texts::NOTICE_ID)
        .expect("notice in thread area");
    assert!(
        notice.origin.x.as_f32()
            >= sidebar_after.origin.x.as_f32() + sidebar_after.size.width.as_f32() - 0.5
    );
}

#[gpui::test]
fn b47_old_failure_stays_away_when_a_message_waits_after_a_started_run(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_failed_window(cx, "failure-queued-after-start");
    apply_projection(
        &mut visual,
        window,
        failed_projection(RUN_ID, "agent-error", "model refused"),
    );
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_some());
    apply_catalog(&mut visual, window, catalog("r2", "running"));
    apply_projection(
        &mut visual,
        window,
        projection(
            json!([
                {"run_id": RUN_ID, "ordinal": 1, "status": "failed", "started_at": "t1"},
                {"run_id": "r2", "ordinal": 2, "status": "running", "started_at": "t2"}
            ]),
            json!([error_item(RUN_ID, "agent-error", "model refused")]),
        ),
    );
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
    apply_catalog(&mut visual, window, catalog("r3", "queued"));
    apply_projection(
        &mut visual,
        window,
        projection(
            json!([
                {"run_id": RUN_ID, "ordinal": 1, "status": "failed", "started_at": "t1"},
                {"run_id": "r2", "ordinal": 2, "status": "running", "started_at": "t2"},
                {"run_id": "r3", "ordinal": 3, "status": "queued"}
            ]),
            json!([error_item(RUN_ID, "agent-error", "model refused")]),
        ),
    );
    assert!(visual.debug_bounds(texts::NOTICE_ID).is_none());
}
