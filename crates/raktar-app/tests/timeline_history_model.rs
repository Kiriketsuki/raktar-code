//! Pure unit tests for older history paging under spec 11 A9.

use std::sync::Arc;
use std::time::Instant;

use raktar_app::route_view::ThreadData;
use raktar_app::stream_controller::StreamController;
use raktar_app::timeline_history::{
    ANCHOR_GAP_EPSILON, ANCHOR_GAP_MAX_PASSES, AnchorGapAction, AnchorGapSample, AnchorGapTarget,
    HISTORY_AUTO_LOAD_BAND, HistoryFinishOutcome, HistoryPageOutcome, HistoryPhase, HistoryState,
    combine_timeline_items, history_failure_reason, merge_older_items,
};
use raktar_app::timeline_history_texts::{
    HISTORY_FAILED_NOTE, HISTORY_INVALID_CURSOR_REASON, HISTORY_UNKNOWN_THREAD_REASON,
    history_failed_notice,
};
use raktar_app::timeline_model::TimelineModel;
use raktar_client::{ClientError, FailureReason, ThreadPhase, ThreadStreamEvent};
use raktar_wire::{ErrorPayload, ErrorTag, ThreadSnapshot};
use serde_json::{Map, Value, json};

fn item(item_id: &str, ordinal: Option<u64>, text: &str) -> Value {
    match ordinal {
        Some(value) => json!({
            "item_id": item_id,
            "ordinal": value,
            "text": text,
        }),
        None => json!({
            "item_id": item_id,
            "text": text,
        }),
    }
}

fn server_error(tag: ErrorTag, message: &str, reason: Option<&str>) -> ClientError {
    let mut payload = ErrorPayload::new(tag, message);
    if let Some(value) = reason {
        let mut details = Map::new();
        details.insert("reason".to_string(), json!(value));
        payload = payload.with_details(details);
    }
    ClientError::server(payload)
}

#[test]
fn a9_b30_snapshot_older_items_controls_visibility() {
    let mut state = HistoryState::new();
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
    assert!(!state.phase().is_visible());

    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    assert_eq!(
        state.phase(),
        &HistoryPhase::Ready {
            token: "tok-1".to_string()
        }
    );
    assert!(state.phase().is_visible());
    assert_eq!(state.phase().token(), Some("tok-1"));

    assert!(state.sync_snapshot("t1", false, Some("tok-1")));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
    assert!(!state.phase().is_visible());
    assert_eq!(state.phase().token(), None);

    assert!(state.sync_snapshot("t1", true, Some("tok-2")));
    assert!(state.sync_snapshot("t1", true, Some("")));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);

    assert!(!state.sync_snapshot("t1", true, None));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
}

#[test]
fn a9_b30_stream_controller_propagates_snapshot_older_history_metadata() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.route_changed(Some("t1".to_string()), now);

    let first = ThreadSnapshot {
        cursor: 1,
        projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
        older_page_token: Some("tok-1".to_string()),
        has_older_items: Some(true),
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(first), now);
    let data = controller.thread_data().expect("thread data");
    assert!(data.has_older_items());
    assert_eq!(data.older_page_token(), Some("tok-1"));

    let cleared = ThreadSnapshot {
        cursor: 2,
        projection: json!({
            "thread": {"thread_id": "t1", "title": "Alpha"},
            "older_page_token": "stale-token"
        }),
        older_page_token: None,
        has_older_items: Some(true),
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(cleared), now);
    let data = controller.thread_data().expect("thread data");
    assert!(data.has_older_items());
    assert_eq!(data.older_page_token(), None);

    let end = ThreadSnapshot {
        cursor: 3,
        projection: json!({
            "thread": {"thread_id": "t1", "title": "Alpha"},
            "older_page_token": "stale-token"
        }),
        older_page_token: None,
        has_older_items: Some(false),
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(end), now);
    let data = controller.thread_data().expect("thread data");
    assert!(!data.has_older_items());
    assert_eq!(data.older_page_token(), None);
}

#[test]
fn a9_b31_manual_press_and_near_top_scroll_request_page_with_token() {
    let mut state = HistoryState::new();
    assert!(state.request_manual().is_none());
    assert!(state.request_near_top(0.0).is_none());

    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let manual = state.request_manual().expect("manual request");
    assert_eq!(manual.thread_id, "t1");
    assert_eq!(manual.token, "tok-1");
    assert!(state.phase().is_loading());

    let mut scroll_state = HistoryState::new();
    assert!(scroll_state.sync_snapshot("t1", true, Some("tok-2")));
    assert!(
        scroll_state
            .request_near_top(HISTORY_AUTO_LOAD_BAND + 1.0)
            .is_none()
    );
    assert!(scroll_state.request_near_top(f32::NAN).is_none());
    assert!(scroll_state.request_near_top(f32::INFINITY).is_none());
    assert!(!scroll_state.phase().is_loading());

    let auto = scroll_state
        .request_near_top(HISTORY_AUTO_LOAD_BAND)
        .expect("auto request inside top band");
    assert_eq!(auto.thread_id, "t1");
    assert_eq!(auto.token, "tok-2");
    assert!(scroll_state.phase().is_loading());
}

#[test]
fn a9_b32_loading_ignores_repeat_manual_and_scroll_requests() {
    let mut state = HistoryState::new();
    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let first = state.request_manual().expect("first request");
    assert!(state.phase().is_loading());
    assert_eq!(state.phase().token(), Some("tok-1"));
    assert!(state.request_manual().is_none());
    assert!(state.request_near_top(0.0).is_none());
    assert_eq!(
        state.phase(),
        &HistoryPhase::Loading {
            request_id: first.request_id,
            token: "tok-1".to_string(),
        }
    );
}

#[test]
fn a9_b33_merge_orders_items_deduplicates_newer_and_moves_scroll() {
    let page_one = vec![item("m3", Some(3), "p1-3"), item("m4", Some(4), "p1-4")];
    let older = merge_older_items(&[], page_one);

    let page_two = vec![
        item("m1", Some(1), "p2-1"),
        item("m2", Some(2), "p2-2"),
        item("m3", Some(3), "p2-3-stale"),
    ];
    let older = merge_older_items(&older, page_two);

    let current = vec![
        item("m4", Some(4), "current-4"),
        item("m5", Some(5), "current-5"),
        item("m-none", None, "no-ordinal"),
    ];
    let combined = combine_timeline_items(&older, &current);

    let summary: Vec<(&str, &str)> = combined
        .iter()
        .map(|entry| {
            let id = entry.get("item_id").and_then(Value::as_str).unwrap_or("");
            let text = entry.get("text").and_then(Value::as_str).unwrap_or("");
            (id, text)
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("m1", "p2-1"),
            ("m2", "p2-2"),
            ("m3", "p1-3"),
            ("m4", "current-4"),
            ("m5", "current-5"),
            ("m-none", "no-ordinal"),
        ]
    );

    assert!(AnchorGapTarget::new("m4".to_string(), ANCHOR_GAP_EPSILON).is_none());
    assert!(AnchorGapTarget::new("m4".to_string(), f32::NAN).is_none());

    // Waits while a parse is pending, then clears once settled.
    let mut target = AnchorGapTarget::new("m4".to_string(), 44.0).expect("target");
    assert_eq!(
        target.step(AnchorGapSample::AnchorGap(44.2), true),
        AnchorGapAction::WaitForParse
    );
    assert_eq!(
        target.step(AnchorGapSample::AnchorGap(44.2), false),
        AnchorGapAction::Clear
    );

    // Clamped error that does not shrink clears instead of looping forever.
    let mut clamped = AnchorGapTarget::new("m4".to_string(), 44.0).expect("clamped");
    assert_eq!(
        clamped.step(AnchorGapSample::AnchorGap(180.0), false),
        AnchorGapAction::ScrollBy(136.0)
    );
    assert_eq!(
        clamped.step(AnchorGapSample::AnchorGap(180.0), false),
        AnchorGapAction::Clear
    );

    // Unmeasured anchor uses previous height or reanchors, bounded by pass cap.
    let mut tall = AnchorGapTarget::new("m4".to_string(), 44.0).expect("tall");
    assert_eq!(
        tall.step(AnchorGapSample::PreviousHeight(600.0), false),
        AnchorGapAction::ScrollToPreviousOffset(556.0)
    );
    assert_eq!(
        tall.step(AnchorGapSample::NeitherMeasured, false),
        AnchorGapAction::Reanchor { back_by: 44.0 }
    );
    tall.reset_progress();
    for step in 0..ANCHOR_GAP_MAX_PASSES {
        let gap = 200.0 - (step as f32 * 10.0);
        assert!(matches!(
            tall.step(AnchorGapSample::AnchorGap(gap), false),
            AnchorGapAction::ScrollBy(_)
        ));
    }
    assert_eq!(
        tall.step(AnchorGapSample::AnchorGap(100.0), false),
        AnchorGapAction::Clear
    );
}

#[test]
fn a9_b34_success_updates_token_and_removes_control_at_end() {
    let mut state = HistoryState::new();
    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let first = state.request_manual().expect("first request");
    let page_one = vec![item("m2", Some(2), "two")];
    let outcome = state.finish(
        first.request_id,
        "t1",
        "tok-1",
        Ok(HistoryPageOutcome {
            items: page_one.clone(),
            next_cursor: Some("tok-2".to_string()),
            has_older_items: true,
        }),
    );
    assert_eq!(outcome, HistoryFinishOutcome::AppliedItems(page_one));
    assert_eq!(
        state.phase(),
        &HistoryPhase::Ready {
            token: "tok-2".to_string()
        }
    );

    let second = state.request_near_top(0.0).expect("second request");
    assert_eq!(second.token, "tok-2");
    let page_two = vec![item("m1", Some(1), "one")];
    let outcome = state.finish(
        second.request_id,
        "t1",
        "tok-2",
        Ok(HistoryPageOutcome {
            items: page_two.clone(),
            next_cursor: Some("ignored".to_string()),
            has_older_items: false,
        }),
    );
    assert_eq!(outcome, HistoryFinishOutcome::AppliedItems(page_two));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
    assert!(!state.phase().is_visible());

    let mut missing_cursor = HistoryState::new();
    assert!(missing_cursor.sync_snapshot("t1", true, Some("tok-3")));
    let req = missing_cursor.request_manual().expect("req");
    let outcome = missing_cursor.finish(
        req.request_id,
        "t1",
        "tok-3",
        Ok(HistoryPageOutcome {
            items: vec![item("m1", Some(1), "one")],
            next_cursor: None,
            has_older_items: true,
        }),
    );
    assert!(matches!(outcome, HistoryFinishOutcome::AppliedItems(_)));
    assert_eq!(missing_cursor.phase(), &HistoryPhase::Hidden);
}

#[test]
fn a9_b35_e12_failure_shows_notice_blocks_auto_load_and_allows_retry() {
    let unknown_thread = server_error(ErrorTag::NotFound, "missing", Some("unknown-thread"));
    assert_eq!(
        history_failure_reason(&unknown_thread),
        HISTORY_UNKNOWN_THREAD_REASON
    );

    let invalid_cursor = server_error(ErrorTag::InvalidRequest, "bad", Some("invalid-cursor"));
    assert_eq!(
        history_failure_reason(&invalid_cursor),
        HISTORY_INVALID_CURSOR_REASON
    );

    let empty_server = server_error(ErrorTag::Unavailable, "   ", None);
    assert_eq!(history_failure_reason(&empty_server), "unavailable");

    let transport = ClientError::transport(FailureReason::NetworkFailure, "network down");
    assert_eq!(history_failure_reason(&transport), "network down");

    assert_eq!(history_failed_notice("  "), HISTORY_FAILED_NOTE);
    assert_eq!(
        history_failed_notice(HISTORY_INVALID_CURSOR_REASON),
        format!("Older history did not load: {HISTORY_INVALID_CURSOR_REASON}")
    );

    let mut state = HistoryState::new();
    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let first = state.request_manual().expect("first request");
    let reason = history_failure_reason(&invalid_cursor);
    let outcome = state.finish(first.request_id, "t1", "tok-1", Err(reason.clone()));
    assert_eq!(outcome, HistoryFinishOutcome::Failed);
    assert!(state.phase().is_failed());
    assert_eq!(state.phase().failure_reason(), Some(reason.as_str()));
    assert_eq!(state.phase().token(), Some("tok-1"));
    assert!(state.request_near_top(0.0).is_none());

    let retry = state.request_manual().expect("manual retry");
    assert_ne!(retry.request_id, first.request_id);
    assert_eq!(retry.token, "tok-1");
    assert!(state.phase().is_loading());
}

#[test]
fn a9_e13_stale_reply_after_new_snapshot_is_dropped_and_same_snapshot_keeps_state() {
    let mut state = HistoryState::new();
    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let stale = state.request_manual().expect("stale request");

    assert!(state.sync_snapshot("t1", true, Some("tok-2")));
    assert_eq!(
        state.phase(),
        &HistoryPhase::Ready {
            token: "tok-2".to_string()
        }
    );

    let dropped = state.finish(
        stale.request_id,
        "t1",
        "tok-1",
        Ok(HistoryPageOutcome {
            items: vec![item("old", Some(1), "stale")],
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(dropped, HistoryFinishOutcome::Ignored);
    assert_eq!(
        state.phase(),
        &HistoryPhase::Ready {
            token: "tok-2".to_string()
        }
    );

    let current = state.request_manual().expect("current request");
    assert!(!state.sync_snapshot("t1", true, Some("tok-2")));
    assert!(state.phase().is_loading());

    let dropped_during_load = state.finish(
        stale.request_id,
        "t1",
        "tok-1",
        Ok(HistoryPageOutcome {
            items: vec![item("old", Some(1), "stale")],
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(dropped_during_load, HistoryFinishOutcome::Ignored);

    let applied = state.finish(
        current.request_id,
        "t1",
        "tok-2",
        Ok(HistoryPageOutcome {
            items: vec![item("new", Some(2), "fresh")],
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert!(matches!(applied, HistoryFinishOutcome::AppliedItems(_)));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);

    assert!(!state.sync_snapshot("t1", true, Some("tok-2")));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);

    state.open_thread(Some("t2".to_string()));
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
    assert!(state.sync_snapshot("t2", true, Some("tok-a")));
    let other_thread = state.request_manual().expect("other thread request");
    assert!(other_thread.request_id > current.request_id);
    assert_eq!(
        state.finish(
            current.request_id,
            "t1",
            "tok-2",
            Ok(HistoryPageOutcome {
                items: vec![],
                next_cursor: None,
                has_older_items: false,
            }),
        ),
        HistoryFinishOutcome::Ignored
    );
}

#[test]
fn a9_e14_empty_page_without_cursor_hides_control() {
    let mut state = HistoryState::new();
    assert!(state.sync_snapshot("t1", true, Some("tok-1")));
    let req = state.request_manual().expect("request");
    let outcome = state.finish(
        req.request_id,
        "t1",
        "tok-1",
        Ok(HistoryPageOutcome {
            items: Vec::new(),
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(outcome, HistoryFinishOutcome::AppliedNoRows);
    assert_eq!(state.phase(), &HistoryPhase::Hidden);
    assert!(!state.phase().is_visible());
}

fn empty_page_snapshot(
    thread_id: &str,
    revision: u64,
    has_older_items: bool,
    older_page_token: Option<&str>,
) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": thread_id},
        "runs": [],
        "pending_requests": [],
        "items": [],
        "has_older_items": has_older_items,
        "older_page_token": older_page_token,
    });
    ThreadData {
        environment_id: None,
        thread_id: thread_id.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn user_message_item(item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": "t1",
        "run_id": "r-older",
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": text,
            "created_at": "2026-12-25T00:00:00Z"
        },
        "updated_at": "2026-12-25T00:00:00Z"
    })
}

fn open_hidden_first_page_model(token: &str) -> TimelineModel {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    let data = empty_page_snapshot("t1", 1, true, Some(token));
    let _ = model.apply_thread_data(Some(&data));
    model
}

#[test]
fn b30_b36_hidden_first_page_suppresses_empty_note_while_history_visible() {
    let mut model = open_hidden_first_page_model("501");
    assert!(model.rows().is_empty());
    assert!(model.history_phase().is_visible());
    assert!(!model.shows_empty_note());

    let req = model.request_older_history().expect("manual request");
    assert!(model.history_phase().is_loading());
    assert!(model.history_phase().is_visible());
    assert!(!model.shows_empty_note());

    let _ = model.finish_older_history(
        req.request_id,
        "t1",
        &req.token,
        Err("network down".to_string()),
    );
    assert!(model.history_phase().is_failed());
    assert!(model.history_phase().is_visible());
    assert!(!model.shows_empty_note());
}

#[test]
fn b30_b36_empty_next_page_without_token_shows_empty_note_and_stops_requests() {
    let mut model = open_hidden_first_page_model("501");
    let req = model.request_older_history().expect("manual request");
    let _ = model.finish_older_history(
        req.request_id,
        "t1",
        &req.token,
        Ok(HistoryPageOutcome {
            items: Vec::new(),
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(model.history_phase(), &HistoryPhase::Hidden);
    assert!(model.shows_empty_note());
    assert!(model.request_older_history().is_none());
    assert!(model.request_older_history_near_top(0.0).is_none());
}

#[test]
fn b30_b34_b36_empty_page_repeating_same_cursor_hides_control_and_shows_empty_note() {
    let mut model = open_hidden_first_page_model("501");
    let req = model.request_older_history().expect("manual request");
    let _ = model.finish_older_history(
        req.request_id,
        "t1",
        &req.token,
        Ok(HistoryPageOutcome {
            items: Vec::new(),
            next_cursor: Some("501".to_string()),
            has_older_items: true,
        }),
    );
    assert_eq!(model.history_phase(), &HistoryPhase::Hidden);
    assert!(model.shows_empty_note());
    assert!(model.request_older_history().is_none());
    assert!(model.request_older_history_near_top(0.0).is_none());
}

#[test]
fn b30_b33_b36_older_visible_items_keep_empty_note_hidden_and_populate_rows() {
    let mut model = open_hidden_first_page_model("501");
    assert!(!model.shows_empty_note());
    let req = model.request_older_history().expect("manual request");
    let older = vec![
        user_message_item("older-1", 1, "First older message"),
        user_message_item("older-2", 2, "Second older message"),
    ];
    let _ = model.finish_older_history(
        req.request_id,
        "t1",
        &req.token,
        Ok(HistoryPageOutcome {
            items: older,
            next_cursor: None,
            has_older_items: false,
        }),
    );
    assert_eq!(model.history_phase(), &HistoryPhase::Hidden);
    assert!(!model.shows_empty_note());
    assert_eq!(model.rows().len(), 2);
}
