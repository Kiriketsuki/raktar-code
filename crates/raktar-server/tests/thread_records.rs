use raktar_core::ThreadRecord;
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, ApprovalRequestRecord, AttemptRecord,
    CapabilityReport, RunRecord, ToValue, Value,
};
use raktar_server::thread_parts::{ThreadProjection, activity_item_json, core_value_json};
use serde_json::json;

const FIXED_TIME: &str = "2027-01-01T00:00:00Z";

fn item() -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: "item-1".to_string(),
        thread_id: "thread-1".to_string(),
        run_id: Some("run-1".to_string()),
        attempt_id: None,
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
        last_visited_at: None,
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
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: vec![item()],
        has_older_items: false,
        older_page_token: None,
        position: 7,
        capability_report: None,
    };
    let projection_json = serde_json::to_value(&projection).expect("projection json");
    assert_eq!(projection_json["items"][0], expected_item_json());
}

fn run_record() -> RunRecord {
    RunRecord {
        run_id: "run-1".to_string(),
        thread_id: "thread-1".to_string(),
        ordinal: 1,
        user_message_id: "message-1".to_string(),
        status: "running".to_string(),
        current_attempt: Some("attempt-1".to_string()),
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: FIXED_TIME.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn attempt_record() -> AttemptRecord {
    AttemptRecord {
        attempt_id: "attempt-1".to_string(),
        run_id: "run-1".to_string(),
        ordinal: 1,
        status: "running".to_string(),
        reason: "initial".to_string(),
        provider_conversation_id: "conversation-1".to_string(),
        started_at: None,
        completed_at: None,
    }
}

fn pending_request() -> ApprovalRequestRecord {
    ApprovalRequestRecord {
        request_id: "request-1".to_string(),
        kind: "command".to_string(),
        state: "pending".to_string(),
        approval_decision: None,
        answer_state: "live".to_string(),
        reason: None,
        created_at: FIXED_TIME.to_string(),
        resolved_at: None,
    }
}

#[test]
fn snapshot_run_attempt_and_request_json_match_their_event_payload_json() {
    let run = run_record();
    let attempt = attempt_record();
    let request = pending_request();
    let projection = ThreadProjection {
        thread: thread_record(),
        runs: vec![run.clone()],
        attempts: vec![attempt.clone()],
        pending_requests: vec![request.clone()],
        items: vec![item()],
        has_older_items: false,
        older_page_token: None,
        position: 7,
        capability_report: None,
    };
    let projection_json = serde_json::to_value(&projection).expect("projection json");
    let run_json = core_value_json(&run.to_value()).expect("run json");
    let attempt_json = core_value_json(&attempt.to_value()).expect("attempt json");
    let request_json = core_value_json(&request.to_value()).expect("request json");
    let mut expected_run = run_json;
    expected_run["attempts"] = json!([attempt_json]);
    assert_eq!(projection_json["runs"][0], expected_run);
    assert_eq!(projection_json["pending_requests"][0], request_json);
}

#[test]
fn b80_activity_item_json_includes_attempt_id_when_set_and_omits_when_none() {
    let mut with_attempt = item();
    with_attempt.attempt_id = Some("attempt-1".to_string());
    let payload_with = ActivityItemChanged {
        item: with_attempt.clone(),
        continues_from: None,
    };
    let payload_with_json = core_value_json(&payload_with.to_value()).expect("payload json");
    let snapshot_with_json = activity_item_json(&with_attempt).expect("snapshot json");
    assert_eq!(snapshot_with_json["attempt_id"], "attempt-1");
    assert_eq!(payload_with_json["item"]["attempt_id"], "attempt-1");

    let without_attempt = item();
    let payload_without = ActivityItemChanged {
        item: without_attempt.clone(),
        continues_from: None,
    };
    let payload_without_json = core_value_json(&payload_without.to_value()).expect("payload json");
    let snapshot_without_json = activity_item_json(&without_attempt).expect("snapshot json");
    assert!(snapshot_without_json.get("attempt_id").is_none());
    assert!(payload_without_json["item"].get("attempt_id").is_none());
}

#[test]
fn b3_b5_thread_projection_json_includes_capability_report_when_set() {
    let with_caps = ThreadProjection {
        thread: thread_record(),
        runs: Vec::new(),
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: false,
        older_page_token: None,
        position: 7,
        capability_report: Some(CapabilityReport::acp_base()),
    };
    let with_caps_json = serde_json::to_value(&with_caps).expect("projection json");
    let report = &with_caps_json["capability_report"];
    assert_eq!(report["turns"]["steer_by_interrupt_and_restart"], true);
    assert_eq!(report["turns"]["active_steering"], false);
    assert_eq!(report["turns"]["queued_messages"], true);

    let without_caps = ThreadProjection {
        capability_report: None,
        ..with_caps
    };
    let without_caps_json = serde_json::to_value(&without_caps).expect("projection json");
    assert!(without_caps_json.get("capability_report").is_none());
}
