mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, FocusHandle, Modifiers, Pixels, TestAppContext, VisualTestContext,
    point, px, size,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::draft_rows_view::{DRAFT_ROW_FIRST_LINE_ID, draft_row_id};
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::local_time::PresentTime;
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::sidebar_discard_host::{
    SIDEBAR_DISCARD_UNDO_ID, draft_discard_id, thread_discard_id, thread_draft_mark_id,
};
use raktar_app::sidebar_view::{SIDEBAR_FOOTER_ID, SIDEBAR_LIST_ID, SIDEBAR_SETTINGS_ID};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::AppClock;
use raktar_app::thread_list_view::{thread_row_id, thread_row_title_id};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, OTHER_THREAD_ID, PROJECT_ID, THREAD_ID, TempDir, connected_snapshot,
    open_window, with_main_view,
};

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const BASE_TS: &str = "2026-12-24T15:32:00Z";
const PIXEL_TOLERANCE: f32 = 1.0;
const EDGE_INSET_PX: f32 = 2.0;
const DRAW_PASSES: usize = 3;
const UNDO_EXPIRE_SECS: u64 = 5;
const NARROW_DOCK_WIDTH: f32 = 768.0;
const NARROW_DOCK_HEIGHT: f32 = 600.0;
const SHORT_WINDOW_WIDTH: f32 = 900.0;
const SHORT_WINDOW_HEIGHT: f32 = 360.0;
const OVERFLOW_THREAD_COUNT: usize = 30;
const SCROLL_DRAFT_COUNT: usize = 16;
const LONG_PROJECT_LEN: usize = 60;
const LONG_TITLE_LEN: usize = 80;

fn set_clock(visual: &mut VisualTestContext, seconds: i64) {
    visual.update(|_, cx| cx.set_global(AppClock(PresentTime::from_unix_seconds(seconds))));
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn tick_clock(visual: &mut VisualTestContext, next_sec: i64, step_secs: u64) {
    set_clock(visual, next_sec);
    visual
        .executor()
        .advance_clock(Duration::from_secs(step_secs));
    visual.run_until_parked();
    draw_settled(visual);
}

fn draft_item(id: &str, created_at_ms: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn thread_texts_for(entries: &[(&str, &str)]) -> SavedThreadTexts {
    let mut threads = BTreeMap::new();
    for (thread_id, text) in entries {
        threads.insert(
            (*thread_id).to_string(),
            vec![ThreadTextEntry {
                text: (*text).to_string(),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            }],
        );
    }
    SavedThreadTexts {
        environments: BTreeMap::from([(ENVIRONMENT_ID.to_string(), threads)]),
    }
}

fn open_layout_window(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    thread_texts: SavedThreadTexts,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(AppClock(PresentTime::from_unix_seconds(BASE_UNIX_SEC)));
    });
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let store = FileStateStore::new(dir.path());
        if !drafts.is_empty() {
            let map: BTreeMap<String, Draft> = drafts
                .into_iter()
                .map(|draft| (draft.draft_id.clone(), draft))
                .collect();
            store.save_drafts(&map).expect("save drafts");
        }
        if !thread_texts.environments.is_empty() {
            store
                .save_thread_texts(&thread_texts)
                .expect("save thread texts");
        }
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::activate(&mut visual);
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn catalog_with(project_title: &str, threads: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: project_title.to_string(),
            workspace_root: String::new(),
            updated_at: Timestamp::from_second(BASE_UNIX_SEC).ok(),
        }]
        .into(),
        threads: threads.into(),
    }
}

fn thread_row(id: &str, title: &str, offset_sec: i64) -> ThreadRow {
    let ts = Timestamp::from_second(BASE_UNIX_SEC + offset_sec).ok();
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: ts,
        updated_at: ts,
        ..Default::default()
    }
}

fn focus_handle(visual: &mut VisualTestContext, window: AnyWindowHandle, handle: &FocusHandle) {
    with_main_view(visual, window, |_view, window, cx| {
        window.focus(handle, cx);
    });
    draw_settled(visual);
}

fn is_focused(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    handle: &FocusHandle,
) -> bool {
    with_main_view(visual, window, |_view, window, _cx| {
        handle.is_focused(window)
    })
}

fn settings_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    let settings = with_main_view(visual, window, |view, _, _| {
        view.sidebar_settings_focus().clone()
    });
    is_focused(visual, window, &settings)
}

fn root_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    let root = with_main_view(visual, window, |view, _, _| view.root_focus().clone());
    is_focused(visual, window, &root)
}

fn route(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Route {
    with_main_view(visual, window, |view, _, _| view.route().clone())
}

fn assert_left_of(left: Bounds<Pixels>, right: Bounds<Pixels>, left_name: &str, right_name: &str) {
    let left_edge = left.right().as_f32();
    let right_edge = right.left().as_f32();
    assert!(
        left_edge <= right_edge + PIXEL_TOLERANCE,
        "{left_name} ({left:?}) overlaps {right_name} ({right:?}): left_right={left_edge}, right_left={right_edge}"
    );
}

fn assert_inside_horizontal(
    inner: Bounds<Pixels>,
    outer: Bounds<Pixels>,
    inner_name: &str,
    outer_name: &str,
) {
    let inner_left = inner.left().as_f32();
    let inner_right = inner.right().as_f32();
    let outer_left = outer.left().as_f32();
    let outer_right = outer.right().as_f32();
    assert!(
        inner_left >= outer_left - PIXEL_TOLERANCE && inner_right <= outer_right + PIXEL_TOLERANCE,
        "{inner_name} ({inner:?}) escapes {outer_name} ({outer:?}): inner=[{inner_left}, {inner_right}], outer=[{outer_left}, {outer_right}]"
    );
}

fn approval_projection() -> Arc<Value> {
    let run = json!({
        "run_id": "r1", "thread_id": THREAD_ID, "ordinal": 1, "user_message_id": "u1",
        "status": "running", "requested_at": BASE_TS, "started_at": BASE_TS,
        "completed_at": null, "on_hold": false
    });
    let pending = json!({
        "request_id": "req-1", "kind": "command", "state": "pending",
        "answer_state": "live", "created_at": BASE_TS
    });
    let user = json!({
        "item_id": "u1", "thread_id": THREAD_ID, "run_id": "r1", "ordinal": 1,
        "type": "message", "status": "completed", "updated_at": BASE_TS,
        "body": {"role": "user", "maker": "user", "text": "run check", "created_at": BASE_TS}
    });
    let card = json!({
        "item_id": "request:req-1", "thread_id": THREAD_ID, "run_id": "r1", "ordinal": 2,
        "type": "approval_request", "status": "waiting", "updated_at": BASE_TS,
        "body": {
            "request_id": "req-1", "kind": "command", "detail": "cargo fmt --check",
            "reason": "Need permission.", "paths_unknown": false, "started_at": BASE_TS
        }
    });
    Arc::new(json!({
        "thread": {"thread_id": THREAD_ID, "title": "Approval thread"},
        "runs": [run], "pending_requests": [pending], "items": [user, card]
    }))
}

fn approval_thread_data() -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Approval thread".to_string()),
        note: None,
        projection: Some(approval_projection()),
        item_overrides: None,
    }
}

fn hover_and_discard_draft_row_layout(visual: &mut VisualTestContext, draft_id: &str) {
    let draft_bounds =
        support::bounds_of(visual, &draft_row_id(draft_id)).expect("draft row bounds");
    visual.simulate_mouse_move(draft_bounds.center(), None, Modifiers::none());
    draw_settled(visual);
    let first_line = visual
        .debug_bounds(DRAFT_ROW_FIRST_LINE_ID)
        .expect("draft first line bounds");
    let draft_discard =
        support::bounds_of(visual, &draft_discard_id(draft_id)).expect("draft discard bounds");
    assert!(
        first_line.size.width > px(0.0),
        "draft first line shrank to zero: {first_line:?}, discard={draft_discard:?}"
    );
    assert_left_of(
        first_line,
        draft_discard,
        "draft first line",
        "draft discard",
    );
    visual.simulate_click(draft_discard.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(visual);
}

fn hover_and_discard_thread_row_layout(visual: &mut VisualTestContext, thread_id: &str) {
    let thread_bounds =
        support::bounds_of(visual, &thread_row_id(thread_id)).expect("thread row bounds");
    visual.simulate_mouse_move(thread_bounds.center(), None, Modifiers::none());
    draw_settled(visual);
    let title =
        support::bounds_of(visual, &thread_row_title_id(thread_id)).expect("thread title bounds");
    let mark = support::bounds_of(visual, &thread_draft_mark_id(thread_id))
        .expect("thread draft mark bounds");
    let thread_discard =
        support::bounds_of(visual, &thread_discard_id(thread_id)).expect("thread discard bounds");
    assert!(
        title.size.width > px(0.0),
        "thread title shrank to zero: {title:?}, mark={mark:?}, discard={thread_discard:?}"
    );
    assert_left_of(title, mark, "thread title", "draft mark");
    assert_left_of(mark, thread_discard, "draft mark", "thread discard");
    visual.simulate_click(thread_discard.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(visual);
}

fn press_draft_discard_key(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    draft_id: &str,
    key: &'static str,
) {
    let row = with_main_view(visual, window, |view, _, _| {
        view.draft_row_focus_handle(draft_id)
            .expect("draft row handle")
    });
    focus_handle(visual, window, &row);
    let discard = with_main_view(visual, window, |view, _, _| {
        view.draft_discard_focus_handle(draft_id)
            .expect("draft discard handle")
    });
    focus_handle(visual, window, &discard);
    support::press(visual, key);
    draw_settled(visual);
}

fn press_thread_discard_key(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    thread_id: &str,
    key: &'static str,
) {
    let row = with_main_view(visual, window, |view, _, _| {
        view.thread_row_focus_handle(thread_id)
            .expect("thread row handle")
    });
    focus_handle(visual, window, &row);
    let discard = with_main_view(visual, window, |view, _, _| {
        view.thread_discard_focus_handle(thread_id)
            .expect("thread discard handle")
    });
    focus_handle(visual, window, &discard);
    support::press(visual, key);
    draw_settled(visual);
}

// 09 B65, B70 to B72, Z13f: narrow sidebar keeps row text, mark, settings and "Undo (2)" clear.
#[gpui::test]
fn b70_b71_b72_narrow_sidebar_keeps_row_words_and_settings_uncovered(cx: &mut TestAppContext) {
    let long_project = "P".repeat(LONG_PROJECT_LEN);
    let long_title = "T".repeat(LONG_TITLE_LEN);
    let drafts = vec![draft_item("d1", 2_000, "Very long draft first line words")];
    let texts = thread_texts_for(&[(OTHER_THREAD_ID, "unsent reply text")]);
    let (_dir, window, mut visual) = open_layout_window(cx, "narrow-layout", drafts, texts);
    visual.simulate_resize(size(px(NARROW_DOCK_WIDTH), px(NARROW_DOCK_HEIGHT)));
    draw_settled(&mut visual);
    let cat = catalog_with(
        &long_project,
        vec![
            thread_row(THREAD_ID, "Open thread", 20),
            thread_row(OTHER_THREAD_ID, &long_title, 10),
        ],
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(cat, cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
    });
    draw_settled(&mut visual);
    hover_and_discard_draft_row_layout(&mut visual, "d1");
    hover_and_discard_thread_row_layout(&mut visual, OTHER_THREAD_ID);
    assert!(support::a11y_tree(&mut visual).contains("Undo 2 discards"));
    let footer = visual
        .debug_bounds(SIDEBAR_FOOTER_ID)
        .expect("footer bounds");
    let settings = visual
        .debug_bounds(SIDEBAR_SETTINGS_ID)
        .expect("settings bounds");
    let undo = visual
        .debug_bounds(SIDEBAR_DISCARD_UNDO_ID)
        .expect("undo bounds");
    assert_left_of(settings, undo, "settings control", "undo (2) control");
    assert_inside_horizontal(settings, footer, "settings control", "sidebar footer");
    assert_inside_horizontal(undo, footer, "undo (2) control", "sidebar footer");
}

fn check_edge_click_pair(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    x: Pixels,
    draft_bounds: Bounds<Pixels>,
    thread_bounds: Bounds<Pixels>,
    hover_first: bool,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(Route::Unknown, window, cx);
    });
    draw_settled(visual);
    if hover_first {
        visual.simulate_mouse_move(draft_bounds.center(), None, Modifiers::none());
        draw_settled(visual);
    }
    visual.simulate_click(point(x, draft_bounds.center().y), Modifiers::none());
    visual.run_until_parked();
    draw_settled(visual);
    assert_eq!(
        route(visual, window),
        Route::Draft {
            draft_id: "d1".to_string()
        },
        "draft edge click x={x:?} hover={hover_first}"
    );
    if hover_first {
        visual.simulate_mouse_move(thread_bounds.center(), None, Modifiers::none());
        draw_settled(visual);
    }
    visual.simulate_click(point(x, thread_bounds.center().y), Modifiers::none());
    visual.run_until_parked();
    draw_settled(visual);
    assert_eq!(
        route(visual, window),
        Route::Thread {
            environment_id: ENVIRONMENT_ID.to_string(),
            thread_id: OTHER_THREAD_ID.to_string(),
        },
        "thread edge click x={x:?} hover={hover_first}"
    );
}

// Z8: clicking at x = 2px and right - 2px opens both draft and thread rows.
#[gpui::test]
fn z8_row_edges_open_draft_and_thread_rows_before_and_during_hover(cx: &mut TestAppContext) {
    let drafts = vec![draft_item("d1", 2_000, "Edge click draft")];
    let texts = thread_texts_for(&[(OTHER_THREAD_ID, "unsent edge text")]);
    let (_dir, window, mut visual) = open_layout_window(cx, "edge-clicks", drafts, texts);
    let cat = catalog_with(
        "Harbor",
        vec![
            thread_row(THREAD_ID, "Alpha", 20),
            thread_row(OTHER_THREAD_ID, "Beta", 10),
        ],
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(cat, cx);
    });
    draw_settled(&mut visual);
    let list_bounds = visual
        .debug_bounds(SIDEBAR_LIST_ID)
        .expect("sidebar list bounds");
    let draft_bounds =
        support::bounds_of(&mut visual, &draft_row_id("d1")).expect("draft row bounds");
    let thread_bounds =
        support::bounds_of(&mut visual, &thread_row_id(OTHER_THREAD_ID)).expect("thread bounds");
    let left_x = list_bounds.left() + px(EDGE_INSET_PX);
    let right_x = list_bounds.right() - px(EDGE_INSET_PX);
    for (x, hover_first) in [
        (left_x, false),
        (right_x, false),
        (left_x, true),
        (right_x, true),
    ] {
        check_edge_click_pair(
            &mut visual,
            window,
            x,
            draft_bounds,
            thread_bounds,
            hover_first,
        );
    }
}

fn assert_row_focused(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    handle: &FocusHandle,
    reason: &str,
) {
    assert!(is_focused(visual, window, handle), "{reason}");
}

// Z6, Z13d, 09 B70: keyboard discard moves draft focus next/prev/undo, keeps thread focus, never approval.
#[gpui::test]
fn z6_z13d_keyboard_discard_focus_for_draft_open_draft_thread_and_approval(
    cx: &mut TestAppContext,
) {
    let drafts = vec![
        draft_item("d2", 2_000, "Top draft"),
        draft_item("d1", 1_000, "Second draft"),
    ];
    let texts = thread_texts_for(&[(OTHER_THREAD_ID, "thread note")]);
    let (_dir, window, mut visual) = open_layout_window(cx, "kbd-focus", drafts, texts);
    let cat = catalog_with(
        "Harbor",
        vec![
            thread_row(THREAD_ID, "Approval thread", 20),
            thread_row(OTHER_THREAD_ID, "Second thread", 10),
        ],
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(cat, cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_thread_data()), cx);
    });
    draw_settled(&mut visual);
    assert!(
        visual
            .debug_bounds("timeline-approval-card-req-1")
            .is_some()
    );
    press_thread_discard_key(&mut visual, window, OTHER_THREAD_ID, "enter");
    let other_row = with_main_view(&mut visual, window, |view, _, _| {
        view.thread_row_focus_handle(OTHER_THREAD_ID)
            .expect("other")
    });
    assert_row_focused(&mut visual, window, &other_row, "thread row keeps focus");
    press_draft_discard_key(&mut visual, window, "d2", "enter");
    let d1_row = with_main_view(&mut visual, window, |view, _, _| {
        view.draft_row_focus_handle("d1").expect("d1 row")
    });
    assert_row_focused(&mut visual, window, &d1_row, "next draft row gets focus");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: "d1".to_string(),
            },
            window,
            cx,
        );
    });
    draw_settled(&mut visual);
    press_draft_discard_key(&mut visual, window, "d1", "space");
    let t1_row = with_main_view(&mut visual, window, |view, _, _| {
        view.thread_row_focus_handle(THREAD_ID).expect("t1 row")
    });
    assert_row_focused(
        &mut visual,
        window,
        &t1_row,
        "thread row gets focus, not approval",
    );
}

// Z6, Z7, Z13d: last draft moves focus to prev/undo, then undo/expiry/prune move focus to settings.
#[gpui::test]
fn z7_z13d_undo_focus_returns_to_settings_on_undo_expiry_and_prune(cx: &mut TestAppContext) {
    let drafts = vec![
        draft_item("d2", 2_000, "Top draft"),
        draft_item("d1", 1_000, "Bottom draft"),
    ];
    let texts = thread_texts_for(&[(THREAD_ID, "prune me")]);
    let (_dir, window, mut visual) = open_layout_window(cx, "kbd-undo-focus", drafts, texts);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog_with("Harbor", Vec::new()), cx);
    });
    draw_settled(&mut visual);
    press_draft_discard_key(&mut visual, window, "d1", "enter");
    let d2_row = with_main_view(&mut visual, window, |view, _, _| {
        view.draft_row_focus_handle("d2").expect("d2 row")
    });
    assert!(is_focused(&mut visual, window, &d2_row));
    press_draft_discard_key(&mut visual, window, "d2", "enter");
    let undo_handle = with_main_view(&mut visual, window, |view, _, _| {
        view.discard_undo_focus_handle().clone()
    });
    assert!(is_focused(&mut visual, window, &undo_handle));
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(settings_focused(&mut visual, window) && !root_focused(&mut visual, window));
    press_draft_discard_key(&mut visual, window, "d1", "enter");
    focus_handle(&mut visual, window, &undo_handle);
    tick_clock(
        &mut visual,
        BASE_UNIX_SEC + UNDO_EXPIRE_SECS as i64,
        UNDO_EXPIRE_SECS,
    );
    assert!(settings_focused(&mut visual, window) && !root_focused(&mut visual, window));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(
            catalog_with("Harbor", vec![thread_row(THREAD_ID, "Alpha", 10)]),
            cx,
        );
    });
    draw_settled(&mut visual);
    press_thread_discard_key(&mut visual, window, THREAD_ID, "enter");
    focus_handle(&mut visual, window, &undo_handle);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog_with("Harbor", Vec::new()), cx);
    });
    draw_settled(&mut visual);
    assert!(settings_focused(&mut visual, window) && !root_focused(&mut visual, window));
}

// Z6: keyboard discard scrolls a clipped next row completely into the sidebar viewport before focus.
#[gpui::test]
fn z6_keyboard_discard_scrolls_target_row_into_view_before_focus(cx: &mut TestAppContext) {
    let drafts: Vec<Draft> = (0..SCROLL_DRAFT_COUNT)
        .map(|index| {
            draft_item(
                &format!("d{index:02}"),
                (index as i64 + 1) * 1_000,
                &format!("Draft line {index}"),
            )
        })
        .collect();
    let (_dir, window, mut visual) =
        open_layout_window(cx, "scroll-focus", drafts, SavedThreadTexts::default());
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw_settled(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog_with("Harbor", Vec::new()), cx);
    });
    draw_settled(&mut visual);
    let list_bounds = visual
        .debug_bounds(SIDEBAR_LIST_ID)
        .expect("sidebar list bounds");
    // Index 7 (d08) is clipped at the bottom of the 246px list; index 8 (d07) is below the list.
    let target_discard = "d08";
    let next_id = "d07";
    let before_next = support::bounds_of(&mut visual, &draft_row_id(next_id));
    assert!(
        before_next.is_none_or(|b| b.bottom().as_f32() > list_bounds.bottom().as_f32()),
        "expected {next_id} to start outside viewport {list_bounds:?}, got {before_next:?}"
    );
    press_draft_discard_key(&mut visual, window, target_discard, "enter");
    let next_bounds = support::bounds_of(&mut visual, &draft_row_id(next_id))
        .expect("next row should be scrolled into view after keyboard discard");
    assert!(
        next_bounds.top().as_f32() >= list_bounds.top().as_f32() - PIXEL_TOLERANCE
            && next_bounds.bottom().as_f32() <= list_bounds.bottom().as_f32() + PIXEL_TOLERANCE,
        "focused row {next_bounds:?} outside list viewport {list_bounds:?}"
    );
    let next_handle = with_main_view(&mut visual, window, |view, _, _| {
        view.draft_row_focus_handle(next_id).expect("next row")
    });
    assert!(is_focused(&mut visual, window, &next_handle));
}

#[gpui::test]
fn b71_overflowing_sidebar_keeps_footer_undo_visible_and_inside_window(cx: &mut TestAppContext) {
    let drafts = vec![draft_item("d1", 2_000, "Overflow draft")];
    let (_dir, window, mut visual) =
        open_layout_window(cx, "overflow-undo", drafts, SavedThreadTexts::default());
    visual.simulate_resize(size(px(SHORT_WINDOW_WIDTH), px(SHORT_WINDOW_HEIGHT)));
    draw_settled(&mut visual);
    let threads: Vec<ThreadRow> = (0..OVERFLOW_THREAD_COUNT)
        .map(|index| {
            thread_row(
                &format!("t{index:02}"),
                &format!("Thread {index}"),
                index as i64,
            )
        })
        .collect();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog_with("Harbor", threads), cx);
    });
    draw_settled(&mut visual);

    let draft_bounds =
        support::bounds_of(&mut visual, &draft_row_id("d1")).expect("draft row bounds");
    visual.simulate_mouse_move(draft_bounds.center(), None, Modifiers::none());
    draw_settled(&mut visual);
    let discard =
        support::bounds_of(&mut visual, &draft_discard_id("d1")).expect("draft discard bounds");
    visual.simulate_click(discard.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(&mut visual);

    let undo = visual
        .debug_bounds(SIDEBAR_DISCARD_UNDO_ID)
        .expect("undo bounds in overflowing sidebar");
    assert!(
        undo.bottom().as_f32() <= SHORT_WINDOW_HEIGHT + PIXEL_TOLERANCE
            && undo.top().as_f32() >= -PIXEL_TOLERANCE,
        "undo control outside short window height {SHORT_WINDOW_HEIGHT}: {undo:?}"
    );
}
