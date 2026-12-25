use super::*;
use crate::route_view::{ItemOverride, ItemOverrides};
use crate::timeline_folds::FoldKind;
use crate::tool_rows::ToolRowKind;
use raktar_client::ThreadPhase;
use serde_json::json;

const TEST_ZONE: &str = "UTC";
const FIXED_NOW_UNIX_SECS: i64 = 1_768_496_465;
const MINUTE_BEFORE_ROLLOVER_UNIX_SECS: i64 = 1_768_496_459;
const MINUTE_AT_ROLLOVER_UNIX_SECS: i64 = 1_768_496_460;
const EXPECTED_STATUS_BEFORE: &str = "Working for 59s";
const EXPECTED_STATUS_AFTER: &str = "Working for 1m 0s";
const EXPECTED_STATUS_FIXED: &str = "Working for 1m 5s";

fn model_at(now_unix_secs: i64) -> TimelineModel {
    TimelineModel::new().with_clock_source(
        LocalZone::named(TEST_ZONE).expect("utc zone"),
        PresentTime::from_unix_seconds(now_unix_secs),
        format_server_time,
    )
}

fn status_label(model: &TimelineModel) -> Option<&str> {
    model.rows().iter().find_map(|row| match row {
        TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Status => Some(tool.label.as_str()),
        _ => None,
    })
}

fn is_status_row(row: &TimelineRow) -> bool {
    matches!(row, TimelineRow::Tool(tool) if tool.kind == ToolRowKind::Status)
}

fn item(id: &str, ordinal: u64, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id, "thread_id": "t1", "run_id": "r1", "ordinal": ordinal,
        "type": kind, "status": status, "body": body, "updated_at": "t"
    })
}

fn data(revision: u64, items: Vec<Value>) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": "t1"},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running",
            "user_message_id": "u1", "started_at": "2026-01-15T17:00:00Z"}],
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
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

fn base_items() -> Vec<Value> {
    vec![
        item(
            "u1",
            1,
            "message",
            "completed",
            json!({"role": "user", "maker": "user", "text": "start", "created_at": "t"}),
        ),
        item("t1", 2, "reasoning", "running", json!({"text": "first"})),
        item("c1", 3, "command", "completed", json!({"title": "cmd"})),
        item(
            "a1",
            4,
            "message",
            "running",
            json!({"role": "assistant", "maker": "agent", "text": "reply", "created_at": "t"}),
        ),
    ]
}

#[test]
fn l6_a_hidden_thought_delta_does_not_build_all_rows() {
    let base = data(1, base_items());
    let mut model = model_at(FIXED_NOW_UNIX_SECS);
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&base));
    let rows = model.rows().to_vec();
    let owners = model.fold_owners.clone();
    let builds = model.full_build_count;
    assert!(!model.row_positions.contains_key("t1"));
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "t1".to_string(),
        item: item(
            "t1",
            2,
            "reasoning",
            "running",
            json!({"text": "first more"}),
        ),
    }));
    let mut next = base;
    next.revision = 2;
    next.item_overrides = Some(Arc::new(overrides));
    let _ = model.apply_thread_data(Some(&next));
    assert_eq!(model.rows(), rows.as_slice());
    assert_eq!(model.fold_owners, owners);
    assert_eq!(model.full_build_count, builds);
    let full = data(3, base_items());
    let _ = model.apply_thread_data(Some(&full));
    assert!(model.full_build_count > builds);
}

#[test]
fn l6_a_visible_thought_delta_does_not_build_all_rows() {
    let base = data(
        1,
        vec![
            item(
                "u1",
                1,
                "message",
                "completed",
                json!({"role": "user", "maker": "user", "text": "start", "created_at": "t"}),
            ),
            item("t1", 2, "reasoning", "running", json!({"text": "first"})),
        ],
    );
    let mut model = model_at(FIXED_NOW_UNIX_SECS);
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&base));
    let rows = model.rows().to_vec();
    let owners = model.fold_owners.clone();
    let builds = model.full_build_count;
    assert!(model.row_positions.contains_key("t1"));
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "t1".to_string(),
        item: item(
            "t1",
            2,
            "reasoning",
            "running",
            json!({"text": "first more"}),
        ),
    }));
    let mut next = base;
    next.revision = 2;
    next.item_overrides = Some(Arc::new(overrides));
    let _ = model.apply_thread_data(Some(&next));
    assert_ne!(model.rows(), rows.as_slice());
    assert_eq!(model.fold_owners, owners);
    assert_eq!(model.full_build_count, builds);
}

fn p1_text(step: usize) -> String {
    let mut words: Vec<String> = (0..=step).map(|index| format!("w{index}")).collect();
    if step >= 9
        && let Some(word) = words.get_mut(9)
    {
        word.push('.');
    }
    words.join(" ")
}

fn p1_data(thought: &str) -> ThreadData {
    let mut items = vec![item(
        "u1",
        1,
        "message",
        "completed",
        json!({"role": "user", "maker": "user", "text": "start", "created_at": "t"}),
    )];
    for index in 0..198 {
        items.push(item(
            &format!("c{index}"),
            index + 2,
            "command",
            "completed",
            json!({"title": format!("cmd {index}")}),
        ));
    }
    items.push(item(
        "t1",
        200,
        "reasoning",
        "running",
        json!({"text": thought}),
    ));
    let projection = json!({
        "thread": {"thread_id": "t1"},
        "runs": [{"run_id": "r1", "ordinal": 1, "status": "running",
            "user_message_id": "u1", "started_at": "2026-01-15T17:00:00Z"}],
        "pending_requests": [],
        "items": items
    });
    ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
        revision: 1,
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

fn p1_model_at(open: bool, base: &ThreadData, now_unix_secs: i64) -> TimelineModel {
    let mut model = model_at(now_unix_secs);
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(base));
    if open {
        let key = model
            .rows()
            .iter()
            .find_map(|row| match row {
                TimelineRow::Fold(fold) if fold.kind == FoldKind::Group => {
                    Some(fold.item_id.clone())
                }
                _ => None,
            })
            .expect("group fold");
        model.toggle_fold_key(&key);
        assert!(model.row_positions.contains_key("t1"));
    } else {
        assert!(!model.row_positions.contains_key("t1"));
    }
    model
}

fn p1_model(open: bool, base: &ThreadData) -> TimelineModel {
    p1_model_at(open, base, FIXED_NOW_UNIX_SECS)
}

#[test]
fn clock_crossing_a_minute_changes_only_the_status_label_when_models_disagree() {
    let base = p1_data("w0");
    let before = p1_model_at(false, &base, MINUTE_BEFORE_ROLLOVER_UNIX_SECS);
    let after = p1_model_at(false, &base, MINUTE_AT_ROLLOVER_UNIX_SECS);
    assert_eq!(status_label(&before), Some(EXPECTED_STATUS_BEFORE));
    assert_eq!(status_label(&after), Some(EXPECTED_STATUS_AFTER));
    assert_ne!(before.rows(), after.rows());
    assert_eq!(before.rows().len(), after.rows().len());
    let changed: Vec<usize> = before
        .rows()
        .iter()
        .zip(after.rows().iter())
        .enumerate()
        .filter_map(|(index, (left, right))| (left != right).then_some(index))
        .collect();
    assert_eq!(changed.len(), 1);
    assert!(
        changed
            .first()
            .and_then(|&index| before.rows().get(index))
            .is_some_and(is_status_row)
    );
    let fixed_first = p1_model(false, &base);
    let fixed_second = p1_model(false, &base);
    assert_eq!(status_label(&fixed_first), Some(EXPECTED_STATUS_FIXED));
    assert_eq!(fixed_first.rows(), fixed_second.rows());
}

#[test]
fn growing_last_thought_rebuilds_only_while_the_label_changes() {
    let base = p1_data("w0");
    for open in [false, true] {
        let mut model = p1_model(open, &base);
        let mut builds = model.full_build_count;
        for step in 1..=50 {
            let mut overrides = ItemOverrides::new();
            overrides.insert(Arc::new(ItemOverride {
                item_id: "t1".to_string(),
                item: item(
                    "t1",
                    200,
                    "reasoning",
                    "running",
                    json!({"text": p1_text(step)}),
                ),
            }));
            let mut next = base.clone();
            next.revision = step as u64 + 1;
            next.item_overrides = Some(Arc::new(overrides));
            let _ = model.apply_thread_data(Some(&next));
            let next_builds = model.full_build_count;
            assert_eq!(next_builds > builds, step <= 9, "open={open} step={step}");
            builds = next_builds;
            let full = p1_model(open, &p1_data(&p1_text(step)));
            assert_eq!(model.rows(), full.rows(), "rows open={open} step={step}");
        }
    }
}
