use super::*;
use serde_json::json;

const EMPTY_PLAN_LABEL: &str = "Plan: 0 of 0 steps done";

fn plan_item(id: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "run_id": "r1",
        "ordinal": 1,
        "type": "plan",
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

#[test]
fn b63_b19_empty_steps_plan_row_shows_zero_of_zero_and_cannot_open() {
    let running = plan_item("p-run", "running", json!({"steps": []}));
    let row = tool_row_from_item(&running, KnownItemType::Plan, false, false).expect("row");
    assert_eq!(row.label, EMPTY_PLAN_LABEL);
    assert!(!row.has_detail);
    assert!(row.plan_open);
    for status in ["completed", "cancelled", "pending"] {
        let ended = plan_item("p-done", status, json!({"steps": []}));
        let row = tool_row_from_item(&ended, KnownItemType::Plan, false, false).expect("row");
        assert_eq!(row.label, EMPTY_PLAN_LABEL);
        assert!(!row.has_detail);
        assert!(!row.plan_open);
    }
}
