use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, TimeDisplay};
use raktar_app::route_view::ThreadData;
use raktar_app::timeline_follow::{
    FollowEvent, FollowMode, FollowState, KEPT_PLACE_LIMIT, KeptPlace, KeptPlaces,
};
use raktar_app::timeline_layout::{
    column_layout, shown_text_height, text_is_foldable, user_box_max_width,
};
use raktar_app::timeline_model::{COPY_FEEDBACK, ClipboardPort, TimelineModel};
use raktar_app::timeline_rows::{
    EarlyMessage, MessageRole, StatusMark, TimelineRow, shows_empty_note, timeline_rows,
};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

fn message(
    id: &str,
    role: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    created: &str,
    updated: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": created},
        "updated_at": updated
    })
}

fn run(id: &str, status: &str) -> Value {
    json!({"run_id": id, "thread_id": "t1", "ordinal": 1, "status": status})
}

fn thread_data(revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({"thread": {"thread_id": "t1"}, "runs": runs, "pending_requests": [], "items": items});
    ThreadData {
        thread_id: "t1".to_string(),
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

fn user_row(rows: &[TimelineRow]) -> &raktar_app::timeline_rows::MessageRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::User(message) => Some(message),
            _ => None,
        })
        .expect("user row")
}

fn messages(rows: &[TimelineRow]) -> Vec<&raktar_app::timeline_rows::MessageRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::User(message) | TimelineRow::Assistant(message) => Some(message),
            TimelineRow::Tool(_) | TimelineRow::Approval(_) => None,
        })
        .collect()
}

fn stand_in_time(
    server: &str,
    _zone: &LocalZone,
    _now: PresentTime,
    style: ClockStyle,
) -> Option<TimeDisplay> {
    let form = match style {
        ClockStyle::TwelveHour => "12h",
        ClockStyle::TwentyFourHour => "24h",
    };
    Some(TimeDisplay {
        time: format!("{form}:{server}"),
        hint: format!("hint:{form}"),
    })
}

struct FakeClipboard {
    copied: Option<String>,
    fail: Option<String>,
}

impl ClipboardPort for FakeClipboard {
    fn write(&mut self, text: &str) -> Result<(), String> {
        if let Some(reason) = &self.fail {
            return Err(reason.clone());
        }
        self.copied = Some(text.to_string());
        Ok(())
    }
}

fn model_with(data: ThreadData) -> TimelineModel {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}

#[test]
fn b7_b9_b10_b11_b13_a4_a5_rows_follow_ordinal_and_skip_unknown_kinds() {
    let user = message(
        "m2",
        "user",
        20,
        "completed",
        "hi\nthere",
        "2026-01-15T17:00:00Z",
        "x",
    );
    let assistant = message(
        "m1",
        "assistant",
        5,
        "completed",
        "answer",
        "2026-01-15T17:00:01Z",
        "2026-01-15T17:00:02Z",
    );
    let unknown =
        json!({"item_id": "x", "ordinal": 9, "type": "reasoning", "status": "running", "body": {}});
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[user, unknown, assistant],
        None,
    );
    let items = messages(&rows);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_id, "m1");
    assert_eq!(items[0].role, MessageRole::Assistant);
    assert_eq!(items[0].time.as_deref(), Some("2026-01-15T17:00:02Z"));
    assert_eq!(items[1].item_id, "m2");
    assert_eq!(items[1].role, MessageRole::User);
    assert_eq!(items[1].text.as_ref(), "hi\nthere");
    assert_eq!(items[1].time.as_deref(), Some("2026-01-15T17:00:00Z"));
}

#[test]
fn b8_a4_early_row_sits_at_end_and_commit_replaces_it() {
    let early = EarlyMessage {
        message_id: "m2".to_string(),
        text: "hello".to_string(),
        created_at: Some("2026-01-15T17:00:00Z".to_string()),
    };
    let first = message(
        "m1",
        "user",
        1,
        "completed",
        "old",
        "2026-01-15T16:00:00Z",
        "x",
    );
    let rows = timeline_rows(
        &Value::Null,
        &[],
        &[],
        std::slice::from_ref(&first),
        Some(&early),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(messages(&rows)[1].item_id, "m2");
    let committed = message(
        "m2",
        "user",
        2,
        "completed",
        "hello",
        "2026-01-15T17:00:00Z",
        "x",
    );
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[first.clone(), committed.clone()],
        Some(&early),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(messages(&rows)[1].status, "completed");
}

#[test]
fn b8_e9_a4_queued_run_removes_the_early_row() {
    let early = EarlyMessage {
        message_id: "m2".to_string(),
        text: "hello".to_string(),
        created_at: None,
    };
    let first = message("m1", "user", 1, "completed", "old", "x", "x");
    let queued_run = json!({"run_id": "r2", "ordinal": 2, "status": "queued",
        "queued_message": {"message_id": "m2", "maker": "user", "text": "hello", "created_at": "x"}});
    let rows = timeline_rows(
        &Value::Null,
        &[queued_run],
        &[],
        std::slice::from_ref(&first),
        Some(&early),
    );
    assert_eq!(rows.len(), 1);
    let mut queued_item = message("m2", "user", 2, "completed", "hello", "x", "x");
    queued_item["run_id"] = json!("r2");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r2", "queued")],
        &[],
        &[first, queued_item],
        Some(&early),
    );
    assert_eq!(rows.len(), 1);
}

#[test]
fn b7_e9_queued_run_items_stay_hidden() {
    let shown = message("m1", "user", 1, "completed", "shown", "x", "x");
    let mut hidden = message("m2", "user", 2, "completed", "held", "x", "x");
    hidden["run_id"] = json!("r2");
    let runs = [
        run("r1", "completed"),
        json!({"run_id": "r2", "status": "queued"}),
    ];
    let rows = timeline_rows(&Value::Null, &runs, &[], &[shown, hidden], None);
    let items = messages(&rows);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item_id, "m1");
}

#[test]
fn b10_b12_b13_e6_e7_a5_status_marks_empty_note_and_streaming() {
    let streaming = message("m1", "assistant", 1, "running", "part", "x", "y");
    let empty = message("m2", "assistant", 2, "completed", "", "x", "y");
    let failed = message("m3", "assistant", 3, "failed", "bad", "x", "y");
    let user = message("m4", "user", 4, "interrupted", "cut", "x", "y");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "failed")],
        &[],
        &[streaming, empty, failed, user],
        None,
    );
    let items = messages(&rows);
    assert!(items[0].streaming);
    assert_eq!(items[0].time, None);
    assert!(items[1].empty_response);
    assert!(items[1].time.is_some());
    assert_eq!(items[2].status_mark, Some(StatusMark::Failed));
    assert_eq!(items[3].status_mark, Some(StatusMark::Interrupted));
}

#[test]
fn b11_b60_a17_copy_control_rules() {
    let first = message("a1", "assistant", 1, "completed", "one", "x", "y");
    let last = message("a2", "assistant", 2, "completed", "**two**", "x", "y");
    let user = message("u1", "user", 3, "completed", "typed", "x", "y");
    let running = [run("r1", "running")];
    let rows = timeline_rows(
        &Value::Null,
        &running,
        &[],
        &[first.clone(), last.clone(), user.clone()],
        None,
    );
    let items = messages(&rows);
    assert!(!items[0].copy_source);
    assert!(!items[1].copy_source);
    assert!(items[2].copy_source);
    assert_eq!(items[2].text.as_ref(), "typed");
    let ended = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[first, last.clone(), user],
        None,
    );
    let items = messages(&ended);
    assert!(items[1].copy_source);
    assert_eq!(items[1].text.as_ref(), "**two**");
    let empty_last = message("a3", "assistant", 3, "completed", "", "x", "y");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[last, empty_last],
        None,
    );
    assert!(!messages(&rows)[1].copy_source);
}

#[test]
fn b36_e1_a10_empty_note_needs_no_rows_and_no_active_run() {
    assert!(shows_empty_note(&[], &[]));
    assert!(!shows_empty_note(&[], &[run("r1", "queued")]));
    assert!(!shows_empty_note(&[], &[run("r1", "running")]));
    assert!(shows_empty_note(&[], &[run("r1", "completed")]));
    let rows = timeline_rows(
        &Value::Null,
        &[],
        &[],
        &[message("m1", "user", 1, "completed", "hi", "x", "y")],
        None,
    );
    assert!(!shows_empty_note(&rows, &[]));
}

#[test]
fn b25_b26_b27_b28_b29_e17_follow_transitions() {
    let state = FollowState::new();
    assert_eq!(state.mode(), FollowMode::Following);
    let state = state.apply(FollowEvent::NewContent);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 200.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    assert!(state.shows_scroll_to_end());
    assert_eq!(
        state.apply(FollowEvent::NewContent).mode(),
        FollowMode::Released { at_end: false }
    );
    let state = state.apply(FollowEvent::JumpToEnd);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::Left);
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 10.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 100.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 5.0,
    });
    assert!(state.is_following());
}

#[test]
fn b25_a8_kept_place_holds_row_offset_open_rows_and_cap() {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    model.toggle_open_row("row-a");
    model.leave_thread("m5", Some(3), -12);
    let saved = model.kept_places().get("t1").expect("saved place");
    assert_eq!(saved.first_row, "m5");
    assert_eq!(saved.block_index, Some(3));
    assert_eq!(saved.offset, -12);
    assert!(saved.open_rows.contains("row-a"));
    assert!(saved.follow_was_on);
    let restored = model.open_thread(Some("t1".to_string())).expect("restored");
    assert_eq!(restored.first_row, "m5");
    assert_eq!(restored.block_index, Some(3));
    assert!(model.is_row_open("row-a"));
    assert!(model.follow().is_following());
    model.open_thread(Some("t2".to_string()));
    model.person_scrolled(200.0);
    model.toggle_open_row("row-b");
    model.leave_thread("m9", None, 4);
    model.open_thread(Some("t1".to_string()));
    let restored = model.open_thread(Some("t2".to_string())).expect("t2 place");
    assert!(!restored.follow_was_on);
    assert!(model.is_row_open("row-b"));
    assert!(model.follow().shows_scroll_to_end());
}

#[test]
fn b25_kept_places_keep_last_hundred_threads() {
    let mut places = KeptPlaces::new();
    for index in 0..KEPT_PLACE_LIMIT + 1 {
        let id = format!("t{index}");
        places.put(
            &id,
            KeptPlace {
                first_row: "m".to_string(),
                block_index: None,
                offset: 0,
                open_rows: BTreeSet::new(),
                expanded_rows: BTreeSet::new(),
                follow_was_on: false,
                at_end: false,
            },
        );
    }
    assert_eq!(places.len(), KEPT_PLACE_LIMIT);
    assert!(places.get("t0").is_none());
    assert!(places.get("t1").is_some());
    assert!(places.take(&format!("t{}", KEPT_PLACE_LIMIT)).is_some());
}

#[test]
fn z2_open_thread_restores_expanded_folded_rows() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "long", "x", "x")],
    ));
    model.toggle_expanded("u1");
    assert!(model.is_expanded("u1"));
    model.leave_thread("default", None, 0);
    model.open_thread(Some("t2".to_string()));
    assert!(!model.is_expanded("u1"));
    model.open_thread(Some("t1".to_string()));
    assert!(model.is_expanded("u1"));
}

#[test]
fn b17_b220_a69_model_uses_clock_style_and_time_source() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message(
            "m1",
            "user",
            1,
            "completed",
            "hi",
            "2026-01-15T17:00:00Z",
            "x",
        )],
    );
    let mut model = TimelineModel::new().with_clock_source(
        LocalZone::named("UTC").expect("zone"),
        PresentTime::from_unix_seconds(0),
        stand_in_time,
    );
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    let time = user_row(model.rows()).time.clone().expect("row time");
    assert_eq!(
        model.time_display(&time).expect("shown").time,
        "24h:2026-01-15T17:00:00Z"
    );
    model.set_clock_style(ClockStyle::TwelveHour);
    assert_eq!(
        model.time_display(&time).expect("shown").time,
        "12h:2026-01-15T17:00:00Z"
    );
    assert_eq!(model.time_display(&time).expect("shown").hint, "hint:12h");
}

#[test]
fn b23_b24_a7_streaming_growth_keeps_row_and_completion_adds_time() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "running")],
        vec![message("m1", "assistant", 1, "running", "part", "x", "t1")],
    ));
    assert!(messages(model.rows())[0].streaming);
    let next = thread_data(
        2,
        vec![run("r1", "completed")],
        vec![message(
            "m1",
            "assistant",
            1,
            "completed",
            "part two",
            "x",
            "t2",
        )],
    );
    assert!(model.apply_thread_data(Some(&next)));
    let row = messages(model.rows())[0];
    assert_eq!(row.item_id, "m1");
    assert_eq!(row.text.as_ref(), "part two");
    assert!(!row.streaming);
    assert_eq!(row.time.as_deref(), Some("t2"));
}

#[test]
fn b60_e19_a17_copy_uses_source_and_reports_a_refusal_with_a_notice() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "typed", "x", "x")],
    ));
    let mut clipboard = FakeClipboard {
        copied: None,
        fail: None,
    };
    assert!(model.copy_row("u1", &mut clipboard, Duration::from_secs(1)));
    assert_eq!(clipboard.copied.as_deref(), Some("typed"));
    assert!(model.is_copied("u1", Duration::from_secs(1)));
    assert!(!model.is_copied("u1", Duration::from_secs(1) + COPY_FEEDBACK));
    assert!(!model.copy_row("missing", &mut clipboard, Duration::from_secs(2)));
    let mut failing = FakeClipboard {
        copied: None,
        fail: Some("refused".to_string()),
    };
    assert!(!model.copy_row("u1", &mut failing, Duration::from_secs(2)));
    assert_eq!(
        model.notice().map(|item| item.reason.as_str()),
        Some("refused")
    );
    model.dismiss_notice();
    assert!(model.notice().is_none());
}

#[test]
fn b8_a4_model_replaces_the_early_row_with_the_committed_item() {
    let mut model = model_with(thread_data(1, vec![], vec![]));
    assert!(model.shows_empty_note());
    let early = EarlyMessage {
        message_id: "m1".to_string(),
        text: "hi".to_string(),
        created_at: None,
    };
    assert!(model.set_early(Some(early.clone())));
    assert_eq!(messages(model.rows())[0].status, "pending");
    let next = thread_data(
        2,
        vec![run("r1", "completed")],
        vec![message("m1", "user", 1, "completed", "hi", "t", "t")],
    );
    assert!(model.apply_thread_data(Some(&next)));
    assert_eq!(messages(model.rows()).len(), 1);
    assert_eq!(messages(model.rows())[0].status, "completed");
    let queued = thread_data(
        3,
        vec![json!({"run_id": "r2", "status": "queued",
            "queued_message": {"message_id": "m2"}})],
        vec![],
    );
    let _ = model.set_early(Some(EarlyMessage {
        message_id: "m2".to_string(),
        text: "q".to_string(),
        created_at: None,
    }));
    let _ = model.apply_thread_data(Some(&queued));
    assert!(messages(model.rows()).is_empty());
}

#[test]
fn b46_b47_a13_column_margins_box_and_fold_sizes() {
    let wide = column_layout(1600.0, 1600.0);
    assert_eq!(wide.width, 736.0);
    assert!(wide.side_margin >= 48.0);
    let narrow = column_layout(639.0, 639.0);
    assert_eq!(narrow.side_margin, 12.0);
    assert_eq!(narrow.width, 615.0);
    let docked = column_layout(1024.0, 768.0);
    assert_eq!(docked.width, 672.0);
    assert_eq!(docked.side_margin, 48.0);
    let narrow_docked = column_layout(700.0, 444.0);
    assert_eq!(narrow_docked.width, 348.0);
    assert_eq!(narrow_docked.side_margin, 48.0);
    assert_eq!(user_box_max_width(736.0), 736.0 * 0.8);
    assert!(text_is_foldable(352.0));
    assert!(!text_is_foldable(351.9));
    assert_eq!(shown_text_height(600.0, false), 176.0);
    assert_eq!(shown_text_height(600.0, true), 600.0);
}

#[test]
fn e10_e15_e16_a11_open_thread_clears_and_keeps_rows_on_phase_change() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("m1", "user", 1, "completed", "hi", "x", "x")],
    );
    let mut model = model_with(data.clone());
    let mut held = data;
    held.revision = 2;
    held.phase = ThreadPhase::Held;
    assert!(!model.apply_thread_data(Some(&held)));
    assert_eq!(model.rows().len(), 1);
    model.open_thread(None);
    assert!(model.rows().is_empty());
    assert!(!model.shows_empty_note());
}
