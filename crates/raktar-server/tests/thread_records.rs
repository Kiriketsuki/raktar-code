use raktar_core::ThreadRecord;
use raktar_messages::{ActivityItemChanged, ActivityItemRecord, ToValue, Value};
use raktar_server::thread_parts::{
    ThreadProjection, activity_item_json, core_value_json,
};
use serde_json::json;

const FIXED_TIME: &str = "2027-01-01T00:00:00Z";

fn item() -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: "item-1".to_string(),
        thread_id: "thread-1".to_string(),
        run_id: Some("run-1".to_string()),
        ordinal: 2,
        item_type: "message".to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text("agent".to_string())),
            ("text".to_string(), Value::Text("Hello".to_string())),
            (
                "created_at".to_string(),
                Value::Text(FIXED_TIME.to_string()),
            ),
        ]),
        updated_at: FIXED_TIME.to_string(),
    }
}

fn thread_record() -> ThreadRecord {
    ThreadRecord {
        thread_id: "thread-1".to_string(),
        project_id: "project-1".to_string(),
        title: "Thread".to_string(),
        status: "idle".to_string(),
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        permission_mode: "unrestricted".to_string(),
        work_style: "normal_work".to_string(),
        retired: false,
        retired_at: None,
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        deleted_at: None,
    }
}

fn expected_item_json() -> serde_json::Value {
    json!({
        "item_id": "item-1",
        "thread_id": "thread-1",
        "run_id": "run-1",
        "ordinal": 2,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": "Hello",
            "created_at": FIXED_TIME
        },
        "updated_at": FIXED_TIME
    })
}

#[test]
fn snapshot_item_json_matches_the_event_payload_item_json() {
    let item = item();
    let payload = ActivityItemChanged {
        item: item.clone(),
        continues_from: Some(5),
    };
    let payload_json = core_value_json(&payload.to_value()).expect("payload json");
    let event_item = payload_json.get("item").cloned().expect("item");
    let snapshot_item = activity_item_json(&item).expect("snapshot json");
    assert_eq!(snapshot_item, event_item);
    assert_eq!(snapshot_item, expected_item_json());
    let mut without_run = item.clone();
    without_run.run_id = None;
    let without_run_json = activity_item_json(&without_run).expect("item json");
    assert!(without_run_json.get("run_id").is_none());
}

#[test]
fn snapshot_projection_items_use_the_same_item_json() {
    let projection = ThreadProjection {
        thread: thread_record(),
        runs: Vec::new(),
        pending_requests: Vec::new(),
        items: vec![item()],
        has_older_items: false,
        older_page_token: None,
        position: 7,
    };
    let projection_json = serde_json::to_value(&projection).expect("projection json");
    assert_eq!(projection_json["items"][0], expected_item_json());
}
