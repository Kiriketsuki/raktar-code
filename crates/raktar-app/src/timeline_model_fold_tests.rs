use super::*;
use crate::route_view::{ItemOverride, ItemOverrides};
use raktar_client::ThreadPhase;
use serde_json::json;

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
    let mut model = TimelineModel::new();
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
    let mut model = TimelineModel::new();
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
