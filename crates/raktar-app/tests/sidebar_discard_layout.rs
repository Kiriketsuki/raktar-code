mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, FocusHandle, Modifiers, Pixels, TestAppContext, VisualTestContext, px,
    size,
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
use raktar_app::sidebar_view::{SIDEBAR_FOOTER_ID, SIDEBAR_SETTINGS_ID};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::AppClock;
use raktar_app::thread_list_view::{thread_row_id, thread_row_title_id};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::json;
use support::composer::{
    ENVIRONMENT_ID, OTHER_THREAD_ID, PROJECT_ID, THREAD_ID, TempDir, connected_snapshot,
    open_window, with_main_view,
};

const BASE_UNIX_SEC: i64 = 1_798_126_320;
const BASE_TS: &str = "2026-12-24T15:32:00Z";
const PIXEL_TOLERANCE: f32 = 1.0;
const DRAW_PASSES: usize = 3;
const NARROW_DOCK_WIDTH: f32 = 768.0;
const NARROW_DOCK_HEIGHT: f32 = 600.0;
const SHORT_WINDOW_WIDTH: f32 = 900.0;
const SHORT_WINDOW_HEIGHT: f32 = 380.0;
const OVERFLOW_THREAD_COUNT: usize = 30;
const LONG_PROJECT_LEN: usize = 60;
const LONG_TITLE_LEN: usize = 80;

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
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

fn approval_thread_data() -> ThreadData {
    let projection = Arc::new(json!({
        "thread": {"thread_id": THREAD_ID, "title": "Approval thread"},
        "runs": [{
            "run_id": "r1",
            "thread_id": THREAD_ID,
            "ordinal": 1,
            "user_message_id": "u1",
            "status": "running",
            "requested_at": BASE_TS,
            "started_at": BASE_TS,
            "completed_at": null,
            "on_hold": false
        }],
        "pending_requests": [{
            "request_id": "req-1",
            "kind": "command",
            "state": "pending",
            "answer_state": "live",
            "created_at": BASE_TS
        }],
        "items": [
            {
                "item_id": "u1",
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 1,
                "type": "message",
                "status": "completed",
                "body": {"role": "user", "maker": "user", "text": "run check", "created_at": BASE_TS},
                "updated_at": BASE_TS
            },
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
                    "detail": "cargo fmt --check",
                    "reason": "Need permission.",
                    "paths_unknown": false,
                    "started_at": BASE_TS
                },
                "updated_at": BASE_TS
            }
        ]
    }));
    ThreadData {
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Approval thread".to_string()),
        note: None,
        projection: Some(projection),
        item_overrides: None,
    }
}

fn hover_and_check_draft_row_layout(visual: &mut VisualTestContext, draft_id: &str) {
    let draft_bounds = visual
        .debug_bounds(&draft_row_id(draft_id))
        .expect("draft row bounds");
    visual.simulate_mouse_move(draft_bounds.center(), None, Modifiers::none());
    draw_settled(visual);
    let first_line = visual
        .debug_bounds(DRAFT_ROW_FIRST_LINE_ID)
        .expect("draft first line bounds");
    let draft_discard = visual
        .debug_bounds(&draft_discard_id(draft_id))
        .expect("draft discard bounds");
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
}

fn hover_and_discard_thread_row_layout(visual: &mut VisualTestContext, thread_id: &str) {
    let thread_bounds = visual
        .debug_bounds(&thread_row_id(thread_id))
        .expect("thread row bounds");
    visual.simulate_mouse_move(thread_bounds.center(), None, Modifiers::none());
    draw_settled(visual);
    let title = visual
        .debug_bounds(&thread_row_title_id(thread_id))
        .expect("thread title bounds");
    let mark = visual
        .debug_bounds(&thread_draft_mark_id(thread_id))
        .expect("thread draft mark bounds");
    let thread_discard = visual
        .debug_bounds(&thread_discard_id(thread_id))
        .expect("thread discard bounds");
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
    hover_and_check_draft_row_layout(&mut visual, "d1");
    hover_and_discard_thread_row_layout(&mut visual, OTHER_THREAD_ID);
    let footer = visual
        .debug_bounds(SIDEBAR_FOOTER_ID)
        .expect("footer bounds");
    let settings = visual
        .debug_bounds(SIDEBAR_SETTINGS_ID)
        .expect("settings bounds");
    let undo = visual
        .debug_bounds(SIDEBAR_DISCARD_UNDO_ID)
        .expect("undo bounds");
    assert_left_of(settings, undo, "settings control", "undo control");
    assert_inside_horizontal(settings, footer, "settings control", "sidebar footer");
    assert_inside_horizontal(undo, footer, "undo control", "sidebar footer");
}

#[gpui::test]
fn b70_keyboard_discard_moves_focus_next_then_previous_then_undo_and_never_approval(
    cx: &mut TestAppContext,
) {
    let drafts = vec![
        draft_item("d2", 2_000, "Top draft"),
        draft_item("d1", 1_000, "Second draft"),
    ];
    let (_dir, window, mut visual) =
        open_layout_window(cx, "kbd-focus", drafts, SavedThreadTexts::default());
    let cat = catalog_with("Harbor", vec![thread_row(THREAD_ID, "Approval thread", 10)]);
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
    press_draft_discard_key(&mut visual, window, "d2", "enter");
    let d1_row = with_main_view(&mut visual, window, |view, _, _| {
        view.draft_row_focus_handle("d1").expect("d1 row handle")
    });
    assert!(
        is_focused(&mut visual, window, &d1_row),
        "focus should move to next draft row d1 after discarding d2"
    );
    press_draft_discard_key(&mut visual, window, "d1", "space");
    let t1_row = with_main_view(&mut visual, window, |view, _, _| {
        view.thread_row_focus_handle(THREAD_ID)
            .expect("t1 row handle")
    });
    assert!(
        is_focused(&mut visual, window, &t1_row),
        "focus should move to thread row t1 and never to the approval card"
    );
}

#[gpui::test]
fn b70_keyboard_discard_last_row_moves_focus_to_previous_then_undo(cx: &mut TestAppContext) {
    let drafts = vec![
        draft_item("d2", 2_000, "Top draft"),
        draft_item("d1", 1_000, "Bottom draft"),
    ];
    let (_dir, window, mut visual) =
        open_layout_window(cx, "kbd-prev-undo", drafts, SavedThreadTexts::default());
    let cat = catalog_with("Harbor", Vec::new());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(cat, cx);
    });
    draw_settled(&mut visual);
    press_draft_discard_key(&mut visual, window, "d1", "enter");
    let d2_row = with_main_view(&mut visual, window, |view, _, _| {
        view.draft_row_focus_handle("d2").expect("d2 row handle")
    });
    assert!(
        is_focused(&mut visual, window, &d2_row),
        "focus should move to previous row d2 when discarding the last row"
    );
    press_draft_discard_key(&mut visual, window, "d2", "enter");
    let undo_handle = with_main_view(&mut visual, window, |view, _, _| {
        view.discard_undo_focus_handle().clone()
    });
    assert!(
        is_focused(&mut visual, window, &undo_handle),
        "focus should move to the undo control when no sidebar row remains"
    );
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

    let draft_bounds = visual
        .debug_bounds(&draft_row_id("d1"))
        .expect("draft row bounds");
    visual.simulate_mouse_move(draft_bounds.center(), None, Modifiers::none());
    draw_settled(&mut visual);
    let discard = visual
        .debug_bounds(&draft_discard_id("d1"))
        .expect("draft discard bounds");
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
