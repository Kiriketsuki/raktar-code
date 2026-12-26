//! Deterministic proof tests for full timeline resets during anchor gap settle.

use super::*;

const SETTLE_ROUNDS: usize = 3;
const BASE_QUEUE_COUNT: usize = 25;
const GROWN_QUEUE_COUNT: usize = 26;
const INITIAL_ITEM_START: usize = 21;
const INITIAL_ITEM_END: usize = 40;
const OLDER_PAGE_START: usize = 11;
const OLDER_PAGE_END: usize = 20;
const LIVE_ROW_END: usize = 41;
const ANCHOR_ROW_SELECTOR: &str = "timeline-row-m21";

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
    let mut h = HistoryQueueHarness::open(cx, name, initial);
    h.set_clock(TEST_CLOCK_UNIX_SECONDS);
    h.scroll_to_very_top();
    let req = h.history.last();
    let before_m21 = h.expect_bounds(ANCHOR_ROW_SELECTOR).origin.y.as_f32();
    (h, req, before_m21)
}

fn older_page_result() -> Result<HistoryPageOutcome, String> {
    Ok(HistoryPageOutcome {
        items: page_items(OLDER_PAGE_START, OLDER_PAGE_END),
        next_cursor: Some("p2".to_string()),
        has_older_items: true,
    })
}

#[gpui::test]
fn b33_clock_tick_during_anchor_gap_settle_keeps_row_place(cx: &mut TestAppContext) {
    let (mut h, req, before_m21) = open_top_with_fixed_clock(cx, "b33-gap-clock-tick");
    let items = page_items(INITIAL_ITEM_START, INITIAL_ITEM_END);
    let rev = h.next_revision();
    let mut grown_data = thread_data(
        THREAD_ID,
        history_proj(many_queued_runs(GROWN_QUEUE_COUNT), items, true, Some("p1")),
    );
    grown_data.revision = rev;

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(),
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
    let rev = h.next_revision();
    let mut grown_data = thread_data(
        THREAD_ID,
        history_proj(
            many_queued_runs(BASE_QUEUE_COUNT),
            page_items(INITIAL_ITEM_START, LIVE_ROW_END),
            true,
            Some("p1"),
        ),
    );
    grown_data.revision = rev;

    with_main_view(&mut h.visual, h.window, |view, _window, cx| {
        let applied = view.finish_timeline_history_load(
            req.request_id,
            &req.thread_id,
            &req.token,
            older_page_result(),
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
