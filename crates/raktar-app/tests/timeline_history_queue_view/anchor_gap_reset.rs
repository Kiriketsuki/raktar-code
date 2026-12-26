//! Deterministic proof and limit tests for full timeline resets during anchor gap settle.

use super::*;

const SETTLE_ROUNDS: usize = 3;
const BASE_QUEUE_COUNT: usize = 25;
const GROWN_QUEUE_COUNT: usize = 26;
const SECOND_GROWN_QUEUE_COUNT: usize = 27;
const INITIAL_ITEM_START: usize = 21;
const INITIAL_ITEM_END: usize = 40;
const OLDER_PAGE_START: usize = 11;
const OLDER_PAGE_END: usize = 20;
const LIVE_ROW_END: usize = 41;
const SECOND_LIVE_ROW_END: usize = 42;
const OTHER_THREAD_ITEMS_START: usize = 1;
const OTHER_THREAD_ITEMS_END: usize = 20;
const PERSON_SCROLL_DOWN_PX: f32 = -260.0;
const TOP_ROW_MARGIN_PX: f32 = 12.0;
const ANCHOR_ROW_SELECTOR: &str = "timeline-row-m21";
const PREV_ROW_SELECTOR: &str = "timeline-row-m20";
const SCROLLED_ROW_SELECTOR: &str = "timeline-row-m23";
const OTHER_RUN_ID: &str = "other-r1";

fn settle_anchor_frames(h: &mut HistoryQueueHarness) {
    for _ in 0..SETTLE_ROUNDS {
        draw_settled(&mut h.visual);
    }
}

fn open_top_with_fixed_clock(
    cx: &mut TestAppContext,
    name: &str,
) -> (HistoryQueueHarness, HistoryLoadRequest, f32) {
    let items = page_items(INITIAL_ITEM_START, INITIAL_ITEM_END);
    let initial = history_proj(many_queued_runs(BASE_QUEUE_COUNT), items, true, Some("p1"));
    let mut h = HistoryQueueHarness::open_with_clock(cx, name, initial, TEST_CLOCK_UNIX_SECONDS);
    h.scroll_to_very_top();
    let req = h.history.last();
    let before_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    (h, req, before_m21)
}

fn older_page_result(has_older_items: bool) -> Result<HistoryPageOutcome, String> {
    Ok(HistoryPageOutcome {
        items: page_items(OLDER_PAGE_START, OLDER_PAGE_END),
        next_cursor: has_older_items.then(|| "p2".to_string()),
        has_older_items,
    })
}

fn next_thread_data_with_history(
    h: &mut HistoryQueueHarness,
    queue_count: usize,
    items: Vec<Value>,
    has_older_items: bool,
    older_page_token: Option<&str>,
) -> ThreadData {
    let rev = h.next_revision();
    let mut data = thread_data(
        THREAD_ID,
        history_proj(
            many_queued_runs(queue_count),
            items,
            has_older_items,
            older_page_token,
        ),
    );
    data.revision = rev;
    data
}

fn next_thread_data(
    h: &mut HistoryQueueHarness,
    queue_count: usize,
    items: Vec<Value>,
) -> ThreadData {
    next_thread_data_with_history(h, queue_count, items, true, Some("p1"))
}

fn other_thread_data(h: &mut HistoryQueueHarness) -> ThreadData {
    let items: Vec<Value> = (OTHER_THREAD_ITEMS_START..=OTHER_THREAD_ITEMS_END)
        .map(|ordinal| {
            json!({
                "item_id": format!("m{ordinal}"),
                "thread_id": OTHER_THREAD_ID,
                "run_id": OTHER_RUN_ID,
                "ordinal": ordinal as u64,
                "type": "message",
                "status": "completed",
                "body": {
                    "role": "user",
                    "maker": "user",
                    "text": format!("Other thread message {ordinal}\nline two\nline three"),
                    "created_at": TIMESTAMP
                },
                "updated_at": TIMESTAMP
            })
        })
        .collect();
    let projection = json!({
        "thread": {
            "thread_id": OTHER_THREAD_ID, "title": "Other", "provider": "local",
            "model": "m1", "permission_mode": "ask_first", "status": "idle"
        },
        "runs": [],
        "pending_requests": [],
        "items": items,
        "has_older_items": false,
        "older_page_token": null
    });
    let mut data = thread_data(OTHER_THREAD_ID, projection);
    data.revision = h.next_revision();
    data
}

#[gpui::test]
fn b33_clock_tick_during_anchor_gap_settle_keeps_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-clock-tick");
    let items = page_items(INITIAL_ITEM_START, INITIAL_ITEM_END);
    let grown_data = next_thread_data(&mut h, GROWN_QUEUE_COUNT, items);

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        cx.set_global(AppClock(PresentTime::from_unix_seconds(
            TEST_CLOCK_UNIX_SECONDS + 1,
        )));
        view.apply_thread_data(Some(grown_data), cx);
    });
    settle_anchor_frames(&mut h);

    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "clock tick during anchor gap settle moved m21: before={before_m21} after={after_m21}"
    );
    let queue_len = with_main_view(&mut h.visual, h.window, |view, _window, _cx| {
        view.queued_messages().len()
    });
    assert_eq!(queue_len, GROWN_QUEUE_COUNT);
}

#[gpui::test]
fn b33_new_live_row_during_anchor_gap_settle_keeps_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-live-row");
    let grown_data = next_thread_data(
        &mut h,
        BASE_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, LIVE_ROW_END),
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        view.apply_thread_data(Some(grown_data), cx);
    });
    settle_anchor_frames(&mut h);

    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "new live row during anchor gap settle moved m21: before={before_m21} after={after_m21}"
    );
}

#[gpui::test]
fn b33_anchor_row_gone_on_reset_keeps_sensible_place(cx: &mut TestAppContext) {
    let (mut h, req, _before_m21) = open_top_with_fixed_clock(cx, "b33-gap-anchor-gone");
    let without_anchor = next_thread_data(
        &mut h,
        BASE_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START + 1, INITIAL_ITEM_END),
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        view.apply_thread_data(Some(without_anchor), cx);
    });
    settle_anchor_frames(&mut h);

    assert!(h.bounds(ANCHOR_ROW_SELECTOR).is_none());
    let list_top = h.expect_bounds("timeline-list").origin.y.as_f32();
    let prev_row = h.expect_bounds(PREV_ROW_SELECTOR);
    assert!(
        prev_row.origin.y.as_f32() <= list_top + TOP_ROW_MARGIN_PX
            && prev_row.bottom().as_f32() > list_top,
        "m20 must stay at a sensible place after anchor removal: list_top={list_top} prev_row={prev_row:?}"
    );
}

#[gpui::test]
fn b33_thread_change_during_anchor_gap_settle_drops_gap(cx: &mut TestAppContext) {
    let (mut h, req, _before_m21) = open_top_with_fixed_clock(cx, "b33-gap-thread-change");

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
    });
    h.open_thread_route(OTHER_THREAD_ID);
    let other_data = other_thread_data(&mut h);
    h.apply_raw_thread(Some(other_data));
    settle_anchor_frames(&mut h);

    assert!(h.bounds(PREV_ROW_SELECTOR).is_some());
    assert!(h.bounds("timeline-row-m1").is_none());
    assert!(h.bounds(SCROLL_TO_END_ID).is_none());
}

#[gpui::test]
fn b33_follow_end_during_anchor_gap_settle_reaches_end(cx: &mut TestAppContext) {
    let (mut h, req, _before_m21) = open_top_with_fixed_clock(cx, "b33-gap-follow-end");

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
    });
    support::draw(&mut h.visual);
    h.click(SCROLL_TO_END_ID);
    let grown_data = next_thread_data(
        &mut h,
        GROWN_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, LIVE_ROW_END),
    );
    h.set_clock(TEST_CLOCK_UNIX_SECONDS + 1);
    h.apply_raw_thread(Some(grown_data));
    settle_anchor_frames(&mut h);

    let q26 = qid(queue_texts::QUEUE_ROW_PREFIX, "q26");
    assert!(h.bounds(&q26).is_some());
    assert!(h.bounds(ANCHOR_ROW_SELECTOR).is_none());
    assert!(h.bounds(SCROLL_TO_END_ID).is_none());
}

#[gpui::test]
fn b33_person_scroll_during_anchor_gap_settle_wins(cx: &mut TestAppContext) {
    let (mut h, req, _before_m21) = open_top_with_fixed_clock(cx, "b33-gap-person-scroll");

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
    });
    support::draw(&mut h.visual);
    h.scroll_pixels(PERSON_SCROLL_DOWN_PX);
    let after_scroll = h.expect_bounds(SCROLLED_ROW_SELECTOR).origin.y.as_f32();

    let grown_data = next_thread_data(
        &mut h,
        GROWN_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, LIVE_ROW_END),
    );
    h.set_clock(TEST_CLOCK_UNIX_SECONDS + 1);
    h.apply_raw_thread(Some(grown_data));
    settle_anchor_frames(&mut h);

    let after_reset = h.expect_bounds(SCROLLED_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_reset - after_scroll).abs() <= PIXEL_TOLERANCE,
        "reset overrode person scroll on m23: before={after_scroll} after={after_reset}"
    );
}

#[gpui::test]
fn b33_two_resets_during_anchor_gap_settle_keep_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-two-resets");
    let first_reset = next_thread_data(
        &mut h,
        GROWN_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, LIVE_ROW_END),
    );
    let second_reset = next_thread_data(
        &mut h,
        SECOND_GROWN_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, SECOND_LIVE_ROW_END),
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        cx.set_global(AppClock(PresentTime::from_unix_seconds(
            TEST_CLOCK_UNIX_SECONDS + 1,
        )));
        view.apply_thread_data(Some(first_reset), cx);
    });
    support::draw(&mut h.visual);
    h.set_clock(TEST_CLOCK_UNIX_SECONDS + 2);
    h.apply_raw_thread(Some(second_reset));
    settle_anchor_frames(&mut h);

    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "two resets during anchor gap settle moved m21: before={before_m21} after={after_m21}"
    );
    let queue_len = with_main_view(&mut h.visual, h.window, |view, _window, _cx| {
        view.queued_messages().len()
    });
    assert_eq!(queue_len, SECOND_GROWN_QUEUE_COUNT);
}

#[gpui::test]
fn b33_last_page_hiding_header_during_reset_keeps_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-last-page-reset");
    let grown_data = next_thread_data(
        &mut h,
        GROWN_QUEUE_COUNT,
        page_items(INITIAL_ITEM_START, LIVE_ROW_END),
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(false),
            cx,
        );
        assert!(applied);
        cx.set_global(AppClock(PresentTime::from_unix_seconds(
            TEST_CLOCK_UNIX_SECONDS + 1,
        )));
        view.apply_thread_data(Some(grown_data), cx);
    });
    settle_anchor_frames(&mut h);

    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    assert!(h.bounds(history_texts::HISTORY_LOAD_CONTROL_ID).is_none());
    assert!(h.bounds(history_texts::HISTORY_LOADING_ID).is_none());
    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "last page hiding header with reset moved m21: before={before_m21} after={after_m21}"
    );
}

#[gpui::test]
fn b33_history_phase_change_without_reset_during_gap_settle_keeps_row_place(
    cx: &mut TestAppContext,
) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-phase-no-reset");
    let phase_only_data = next_thread_data_with_history(
        &mut h,
        BASE_QUEUE_COUNT,
        page_items(OLDER_PAGE_START, INITIAL_ITEM_END),
        false,
        None,
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        assert_eq!(
            view.timeline_history_phase(cx),
            HistoryPhase::Ready {
                token: "p2".to_string(),
            }
        );
        view.apply_thread_data(Some(phase_only_data), cx);
    });
    settle_anchor_frames(&mut h);

    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    assert!(h.bounds(history_texts::HISTORY_LOAD_CONTROL_ID).is_none());
    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "history phase change without reset moved m21: before={before_m21} after={after_m21}"
    );
}

#[gpui::test]
fn b33_history_phase_change_with_reset_during_gap_settle_keeps_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-phase-with-reset");
    let phase_and_row_data = next_thread_data_with_history(
        &mut h,
        BASE_QUEUE_COUNT,
        page_items(OLDER_PAGE_START, LIVE_ROW_END),
        false,
        None,
    );

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(true),
            cx,
        );
        assert!(applied);
        assert_eq!(
            view.timeline_history_phase(cx),
            HistoryPhase::Ready {
                token: "p2".to_string(),
            }
        );
        view.apply_thread_data(Some(phase_and_row_data), cx);
    });
    settle_anchor_frames(&mut h);

    assert_eq!(h.history_phase(), HistoryPhase::Hidden);
    assert!(h.bounds(history_texts::HISTORY_LOAD_CONTROL_ID).is_none());
    let after_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    assert!(
        (after_m21 - before_m21).abs() <= PIXEL_TOLERANCE,
        "history phase change with reset moved m21: before={before_m21} after={after_m21}"
    );
}
