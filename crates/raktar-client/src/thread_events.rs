use std::collections::HashSet;

use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    ATTEMPT_CREATED_EVENT, ATTEMPT_UPDATED_EVENT, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_CREATED_EVENT, THREAD_PERMISSION_MODE_SET_EVENT, THREAD_REACTIVATED_EVENT,
    THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, THREAD_VISITED_EVENT,
};
use serde_json::Value;

const EVENT_PAYLOAD_FIELD: &str = "payload";
const THREAD_FIELD: &str = "thread";
const RUNS_FIELD: &str = "runs";
const ATTEMPTS_FIELD: &str = "attempts";
const RUN_ID_FIELD: &str = "run_id";
const ATTEMPT_ID_FIELD: &str = "attempt_id";
const ITEMS_FIELD: &str = "items";
const ITEM_ID_FIELD: &str = "item_id";
const ITEM_TYPE_FIELD: &str = "type";
const ITEM_TYPE_NOTICE: &str = "notice";
const PAYLOAD_ITEM_FIELD: &str = "item";
const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const REQUEST_ID_FIELD: &str = "request_id";
const CREATED_AT_FIELD: &str = "created_at";
const ORDINAL_FIELD: &str = "ordinal";
const MISSING_ORDINAL: u64 = u64::MAX;
const STATUS_FIELD: &str = "status";
const ON_HOLD_FIELD: &str = "on_hold";
const STARTED_AT_FIELD: &str = "started_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
const OCCURRED_AT_FIELD: &str = "occurred_at";
const UPDATED_AT_FIELD: &str = "updated_at";
const THREAD_STATUS_IDLE: &str = "idle";
const THREAD_STATUS_QUEUED: &str = "queued";
const THREAD_STATUS_CANCELLED: &str = "cancelled";

pub(crate) fn apply_event(
    projection: &mut Value,
    event_type: &str,
    event: &Value,
    has_older_items: bool,
) {
    let Some(payload) = event.get(EVENT_PAYLOAD_FIELD) else {
        return;
    };
    let run_changed = matches!(event_type, RUN_CREATED_EVENT | RUN_UPDATED_EVENT);
    match event_type {
        THREAD_CREATED_EVENT
        | THREAD_RENAMED_EVENT
        | THREAD_PERMISSION_MODE_SET_EVENT
        | THREAD_RETIRED_EVENT
        | THREAD_REACTIVATED_EVENT
        | THREAD_VISITED_EVENT => set_thread(projection, payload.clone()),
        RUN_CREATED_EVENT | RUN_UPDATED_EVENT => upsert_run(projection, payload.clone()),
        ATTEMPT_CREATED_EVENT | ATTEMPT_UPDATED_EVENT => {
            upsert_attempt(projection, payload.clone())
        }
        APPROVAL_REQUEST_PENDING_EVENT => upsert_pending_request(projection, payload.clone()),
        APPROVAL_REQUEST_ENDED_EVENT => remove_pending_request(projection, payload),
        ACTIVITY_ITEM_CHANGED_EVENT => {
            apply_activity_item(projection, payload, has_older_items);
        }
        _ => {}
    }
    if run_changed {
        prune_queued_run_items(projection);
        update_thread_status(projection, event);
    }
}

fn set_thread(projection: &mut Value, record: Value) {
    if let Some(object) = projection.as_object_mut() {
        object.insert(THREAD_FIELD.to_string(), record);
    }
}

fn upsert_run(projection: &mut Value, mut record: Value) {
    let Some(run_id) = text_field(&record, RUN_ID_FIELD) else {
        return;
    };
    let Some(rows) = array_field(projection, RUNS_FIELD) else {
        return;
    };
    if let Some(existing) = rows
        .iter_mut()
        .find(|row| text_field(row, RUN_ID_FIELD).as_deref() == Some(run_id.as_str()))
    {
        let attempts = existing.get(ATTEMPTS_FIELD).cloned();
        *existing = record;
        if let Some(attempts) = attempts {
            insert_missing(existing, ATTEMPTS_FIELD, attempts);
        }
    } else {
        insert_missing(&mut record, ATTEMPTS_FIELD, Value::Array(Vec::new()));
        rows.push(record);
    }
    sort_rows(rows, ORDINAL_FIELD);
}

fn upsert_attempt(projection: &mut Value, record: Value) {
    let Some(run_id) = text_field(&record, RUN_ID_FIELD) else {
        return;
    };
    let Some(attempt_id) = text_field(&record, ATTEMPT_ID_FIELD) else {
        return;
    };
    let Some(run) = projection
        .get_mut(RUNS_FIELD)
        .and_then(Value::as_array_mut)
        .and_then(|rows| {
            rows.iter_mut()
                .find(|row| text_field(row, RUN_ID_FIELD).as_deref() == Some(run_id.as_str()))
        })
    else {
        return;
    };
    let Some(attempts) = array_field(run, ATTEMPTS_FIELD) else {
        return;
    };
    if let Some(existing) = attempts
        .iter_mut()
        .find(|row| text_field(row, ATTEMPT_ID_FIELD).as_deref() == Some(attempt_id.as_str()))
    {
        *existing = record;
    } else {
        attempts.push(record);
    }
    sort_rows(attempts, ORDINAL_FIELD);
}

fn upsert_pending_request(projection: &mut Value, record: Value) {
    let Some(request_id) = text_field(&record, REQUEST_ID_FIELD) else {
        return;
    };
    let Some(rows) = array_field(projection, PENDING_REQUESTS_FIELD) else {
        return;
    };
    if let Some(existing) = rows
        .iter_mut()
        .find(|row| text_field(row, REQUEST_ID_FIELD).as_deref() == Some(request_id.as_str()))
    {
        *existing = record;
    } else {
        rows.push(record);
    }
    rows.sort_by_key(|row| {
        (
            text_field(row, CREATED_AT_FIELD).unwrap_or_default(),
            text_field(row, REQUEST_ID_FIELD).unwrap_or_default(),
        )
    });
}

fn remove_pending_request(projection: &mut Value, payload: &Value) {
    let Some(request_id) = text_field(payload, REQUEST_ID_FIELD) else {
        return;
    };
    let Some(rows) = array_field(projection, PENDING_REQUESTS_FIELD) else {
        return;
    };
    rows.retain(|row| text_field(row, REQUEST_ID_FIELD).as_deref() != Some(request_id.as_str()));
}

fn apply_activity_item(projection: &mut Value, payload: &Value, has_older_items: bool) {
    let Some(item) = payload.get(PAYLOAD_ITEM_FIELD) else {
        return;
    };
    if item_belongs_to_hidden_run(projection, item) {
        return;
    }
    apply_item_update(projection, item.clone(), has_older_items);
}

fn item_belongs_to_hidden_run(projection: &Value, item: &Value) -> bool {
    if is_notice_item(item) {
        return false;
    }
    let Some(run_id) = item.get(RUN_ID_FIELD).and_then(Value::as_str) else {
        return false;
    };
    let Some(runs) = projection.get(RUNS_FIELD).and_then(Value::as_array) else {
        return false;
    };
    let Some(run) = runs
        .iter()
        .find(|row| row.get(RUN_ID_FIELD).and_then(Value::as_str) == Some(run_id))
    else {
        return false;
    };
    let items = projection
        .get(ITEMS_FIELD)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    run_items_hidden(run, items)
}

fn prune_queued_run_items(projection: &mut Value) {
    // Prune only queued runs so recovery cancel of preparing keeps its user message before notice.
    let Some(runs) = projection.get(RUNS_FIELD).and_then(Value::as_array) else {
        return;
    };
    let queued: HashSet<String> = runs
        .iter()
        .filter(|run| run.get(STATUS_FIELD).and_then(Value::as_str) == Some(THREAD_STATUS_QUEUED))
        .filter_map(|run| text_field(run, RUN_ID_FIELD))
        .collect();
    if queued.is_empty() {
        return;
    }
    let Some(items) = projection
        .get_mut(ITEMS_FIELD)
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    items.retain(|item| {
        if is_notice_item(item) {
            return true;
        }
        item.get(RUN_ID_FIELD)
            .and_then(Value::as_str)
            .is_none_or(|run_id| !queued.contains(run_id))
    });
}

fn run_items_hidden(run: &Value, items: &[Value]) -> bool {
    let status = run.get(STATUS_FIELD).and_then(Value::as_str).unwrap_or("");
    if status == THREAD_STATUS_QUEUED {
        return true;
    }
    if status != THREAD_STATUS_CANCELLED
        || run.get(STARTED_AT_FIELD).and_then(Value::as_str).is_some()
    {
        return false;
    }
    let Some(run_id) = run.get(RUN_ID_FIELD).and_then(Value::as_str) else {
        return false;
    };
    !items.iter().any(|item| {
        item.get(RUN_ID_FIELD).and_then(Value::as_str) == Some(run_id) && is_notice_item(item)
    })
}

fn is_notice_item(item: &Value) -> bool {
    item.get(ITEM_TYPE_FIELD).and_then(Value::as_str) == Some(ITEM_TYPE_NOTICE)
}

fn apply_item_update(projection: &mut Value, item: Value, has_older_items: bool) {
    let Some(item_id) = text_field(&item, ITEM_ID_FIELD) else {
        return;
    };
    let Some(rows) = array_field(projection, ITEMS_FIELD) else {
        return;
    };
    if let Some(row) = rows
        .iter_mut()
        .find(|row| text_field(row, ITEM_ID_FIELD).as_deref() == Some(item_id.as_str()))
    {
        *row = item;
        sort_rows(rows, ORDINAL_FIELD);
        return;
    }
    if has_older_items && older_than_oldest(rows.as_slice(), &item) {
        return;
    }
    rows.push(item);
    sort_rows(rows, ORDINAL_FIELD);
}

fn older_than_oldest(rows: &[Value], item: &Value) -> bool {
    let Some(item_ordinal) = ordinal_of(item) else {
        return false;
    };
    rows.iter()
        .filter_map(ordinal_of)
        .min()
        .is_some_and(|oldest| item_ordinal < oldest)
}

fn update_thread_status(projection: &mut Value, event: &Value) {
    let Some(runs) = projection.get(RUNS_FIELD).and_then(Value::as_array) else {
        return;
    };
    let status = presented_status(runs);
    if let Some(thread) = projection
        .get_mut(THREAD_FIELD)
        .and_then(Value::as_object_mut)
    {
        let unchanged = thread.get(STATUS_FIELD).and_then(Value::as_str) == Some(status.as_str());
        if unchanged {
            return;
        }
        thread.insert(STATUS_FIELD.to_string(), Value::String(status));
        if let Some(occurred_at) = event.get(OCCURRED_AT_FIELD).and_then(Value::as_str) {
            thread.insert(
                UPDATED_AT_FIELD.to_string(),
                Value::String(occurred_at.to_string()),
            );
        }
    }
}

fn presented_status(runs: &[Value]) -> String {
    let mut ordered: Vec<&Value> = runs.iter().collect();
    ordered.sort_by_key(|run| ordinal_of(run).unwrap_or(MISSING_ORDINAL));
    let mut status = THREAD_STATUS_IDLE;
    for (index, run) in ordered.iter().enumerate() {
        let Some(current) = run.get(STATUS_FIELD).and_then(Value::as_str) else {
            continue;
        };
        let earlier = ordered.get(..index).unwrap_or(&[]);
        if !run_excluded(run, earlier) {
            status = current;
        }
    }
    status.to_string()
}

fn run_excluded(run: &Value, earlier: &[&Value]) -> bool {
    let status = run.get(STATUS_FIELD).and_then(Value::as_str).unwrap_or("");
    let on_hold = run
        .get(ON_HOLD_FIELD)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if status == THREAD_STATUS_QUEUED && on_hold {
        return true;
    }
    if status != THREAD_STATUS_CANCELLED
        || run.get(STARTED_AT_FIELD).and_then(Value::as_str).is_some()
    {
        return false;
    }
    let Some(cancelled_ordinal) = ordinal_of(run) else {
        return false;
    };
    earlier.iter().any(|other| {
        ordinal_of(other).is_some_and(|ordinal| ordinal < cancelled_ordinal)
            && other.get(STATUS_FIELD).and_then(Value::as_str) != Some(THREAD_STATUS_QUEUED)
            && outlives(other, run)
    })
}

fn outlives(earlier: &Value, cancelled: &Value) -> bool {
    let earlier_at = earlier.get(COMPLETED_AT_FIELD).and_then(Value::as_str);
    let cancelled_at = cancelled.get(COMPLETED_AT_FIELD).and_then(Value::as_str);
    match (earlier_at, cancelled_at) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(earlier), Some(cancelled)) => earlier >= cancelled,
    }
}

fn sort_rows(rows: &mut [Value], field: &str) {
    rows.sort_by_key(|row| {
        row.get(field)
            .and_then(Value::as_u64)
            .unwrap_or(MISSING_ORDINAL)
    });
}

fn ordinal_of(row: &Value) -> Option<u64> {
    row.get(ORDINAL_FIELD).and_then(Value::as_u64)
}

fn text_field(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).map(str::to_string)
}

fn insert_missing(record: &mut Value, field: &str, value: Value) {
    if let Some(object) = record.as_object_mut()
        && !object.contains_key(field)
    {
        object.insert(field.to_string(), value);
    }
}

fn array_field<'a>(value: &'a mut Value, field: &str) -> Option<&'a mut Vec<Value>> {
    let object = value.as_object_mut()?;
    if !matches!(object.get(field), Some(Value::Array(_))) {
        object.insert(field.to_string(), Value::Array(Vec::new()));
    }
    object.get_mut(field)?.as_array_mut()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::THREAD_STATUS_CANCELLED;
    use super::THREAD_STATUS_IDLE;
    use super::presented_status;

    const TIME: &str = "2026-12-21T16:00:00Z";
    const TIME_2: &str = "2026-12-21T17:00:00Z";
    const TIME_3: &str = "2026-12-21T18:00:00Z";

    fn run(run_id: &str, ordinal: u64, status: &str) -> Value {
        json!({"run_id": run_id, "ordinal": ordinal, "status": status})
    }

    fn with_completed_at(mut run: Value, time: &str) -> Value {
        run["completed_at"] = json!(time);
        run
    }

    #[test]
    fn b14_b2_presented_status_skips_held_queued_run() {
        let mut held = run("run-3", 3, "queued");
        held["on_hold"] = json!(true);
        assert_eq!(presented_status(&[held.clone()]), THREAD_STATUS_IDLE);
        let earlier = with_completed_at(run("run-1", 1, "completed"), TIME_3);
        let cancelled = with_completed_at(run("run-2", 2, THREAD_STATUS_CANCELLED), TIME_2);
        assert_eq!(presented_status(&[earlier, cancelled, held]), "completed");
    }

    #[test]
    fn b15_b2_b3_presented_status_skips_outlived_cancelled_run() {
        let earlier = with_completed_at(run("run-1", 1, "completed"), TIME_3);
        let cancelled = with_completed_at(run("run-2", 2, THREAD_STATUS_CANCELLED), TIME_2);
        assert_eq!(presented_status(&[earlier, cancelled]), "completed");
        let early = with_completed_at(run("run-1", 1, "completed"), TIME);
        let late_cancel = with_completed_at(run("run-2", 2, THREAD_STATUS_CANCELLED), TIME_2);
        assert_eq!(
            presented_status(&[early, late_cancel]),
            THREAD_STATUS_CANCELLED
        );
        let in_flight = run("run-1", 1, "running");
        let cancelled_later = with_completed_at(run("run-2", 2, THREAD_STATUS_CANCELLED), TIME_2);
        assert_eq!(presented_status(&[in_flight, cancelled_later]), "running");
    }
}
