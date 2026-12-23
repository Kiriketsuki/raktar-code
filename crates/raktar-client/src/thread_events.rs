use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    ATTEMPT_CREATED_EVENT, ATTEMPT_UPDATED_EVENT, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_CREATED_EVENT, THREAD_REACTIVATED_EVENT, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT,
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
        | THREAD_RETIRED_EVENT
        | THREAD_REACTIVATED_EVENT => set_thread(projection, payload.clone()),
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
            ensure_field(existing, ATTEMPTS_FIELD, attempts);
        }
    } else {
        ensure_field(&mut record, ATTEMPTS_FIELD, Value::Array(Vec::new()));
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
    let Some(run) = runs_mut(projection).and_then(|rows| {
        rows.iter_mut()
            .find(|row| text_field(row, RUN_ID_FIELD).as_deref() == Some(run_id.as_str()))
    }) else {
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
    apply_item_update(projection, item.clone(), has_older_items);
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
    let mut presented = None;
    for run in &ordered {
        if !run_excluded(run, &ordered) {
            presented = Some(*run);
        }
    }
    presented
        .and_then(|run| run.get(STATUS_FIELD).and_then(Value::as_str))
        .unwrap_or(THREAD_STATUS_IDLE)
        .to_string()
}

fn run_excluded(run: &Value, ordered: &[&Value]) -> bool {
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
    outlived_by_earlier_run(run, ordered)
}

fn outlived_by_earlier_run(cancelled: &Value, ordered: &[&Value]) -> bool {
    let Some(cancelled_ordinal) = ordinal_of(cancelled) else {
        return false;
    };
    ordered.iter().any(|earlier| {
        ordinal_of(earlier).is_some_and(|ordinal| ordinal < cancelled_ordinal)
            && earlier.get(STATUS_FIELD).and_then(Value::as_str) != Some(THREAD_STATUS_QUEUED)
            && outlives(earlier, cancelled)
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

fn ensure_field(record: &mut Value, field: &str, value: Value) {
    if let Some(object) = record.as_object_mut()
        && !object.contains_key(field)
    {
        object.insert(field.to_string(), value);
    }
}

fn runs_mut(projection: &mut Value) -> Option<&mut Vec<Value>> {
    projection.get_mut(RUNS_FIELD)?.as_array_mut()
}

fn array_field<'a>(value: &'a mut Value, field: &str) -> Option<&'a mut Vec<Value>> {
    let object = value.as_object_mut()?;
    if !matches!(object.get(field), Some(Value::Array(_))) {
        object.insert(field.to_string(), Value::Array(Vec::new()));
    }
    object.get_mut(field)?.as_array_mut()
}
