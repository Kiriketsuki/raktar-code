//! Adapter from catalog wire rows to the plain route rows.

use jiff::Timestamp;
use raktar_client::CatalogStreamEvent;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CATALOG_ROW_ID_FIELD, PAYLOAD_FIELD_WORKSPACE_ROOT,
};
use serde_json::Value;

use crate::catalog_data::{
    CREATED_AT_FIELD, LAST_PERSON_MESSAGE_AT_FIELD, PROVIDER_FIELD, PendingRequestRow,
    PresentedRunRow, ProjectRow, ServerVisitTime, ThreadRow, UPDATED_AT_FIELD,
};

pub(crate) const ID_FIELD: &str = CATALOG_ROW_ID_FIELD;
pub(crate) const TITLE_FIELD: &str = "title";
const INVALID_THREAD_TIME_LOG_EVENT: &str = "catalog_thread_time_invalid";
const PROJECT_ID_FIELD: &str = "project_id";
const RETIRED_FIELD: &str = "retired";
const REVIVED_AT_FIELD: &str = "revived_at";
const PRESENTED_RUN_FIELD: &str = "presented_run";
const PENDING_REQUEST_FIELD: &str = "pending_request";
const LAST_VISITED_AT_FIELD: &str = "last_visited_at";
const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const REQUESTED_AT_FIELD: &str = "requested_at";
const STARTED_AT_FIELD: &str = "started_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
const REQUEST_ID_FIELD: &str = "request_id";
const KIND_FIELD: &str = "kind";

pub(crate) fn removed_thread_ids(event: &CatalogStreamEvent) -> Vec<String> {
    let CatalogStreamEvent::Update(update) = event else {
        return Vec::new();
    };
    update
        .change
        .iter()
        .filter(|change| change.change_type == CATALOG_CHANGE_THREAD_REMOVED)
        .filter_map(|change| {
            change.id.clone().or_else(|| {
                change
                    .record
                    .as_ref()
                    .and_then(|record| record.get(ID_FIELD))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        })
        .collect()
}

pub(crate) fn project_row(value: &Value) -> Option<ProjectRow> {
    let project_id = value.get(ID_FIELD)?.as_str()?.to_string();
    Some(ProjectRow {
        project_id,
        title: text_field(value, TITLE_FIELD),
        workspace_root: text_field(value, PAYLOAD_FIELD_WORKSPACE_ROOT),
        updated_at: parse_time(&text_field(value, UPDATED_AT_FIELD)),
    })
}

pub(crate) fn thread_row(value: &Value) -> Option<ThreadRow> {
    let thread_id = value.get(ID_FIELD)?.as_str()?.to_string();
    Some(ThreadRow {
        thread_id: thread_id.clone(),
        project_id: text_field(value, PROJECT_ID_FIELD),
        title: text_field(value, TITLE_FIELD),
        retired: value
            .get(RETIRED_FIELD)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        created_at: parse_time_field(value, CREATED_AT_FIELD, &thread_id),
        updated_at: parse_time_field(value, UPDATED_AT_FIELD, &thread_id),
        last_person_message_at: parse_time_field(value, LAST_PERSON_MESSAGE_AT_FIELD, &thread_id),
        provider: text_field(value, PROVIDER_FIELD),
        revived_at: parse_time_field(value, REVIVED_AT_FIELD, &thread_id),
        presented_run: parse_presented_run(value, &thread_id),
        pending_request: parse_pending_request(value, &thread_id),
        last_visited_at: parse_server_visit_time(value, &thread_id),
    })
}

fn parse_time(text: &str) -> Option<Timestamp> {
    text.parse::<Timestamp>().ok()
}

fn parse_time_field(value: &Value, field: &str, thread_id: &str) -> Option<Timestamp> {
    let raw = value.get(field)?;
    if raw.is_null() {
        return None;
    }
    let parsed = raw.as_str().and_then(parse_time);
    if parsed.is_none() {
        log_invalid_thread_time(thread_id);
    }
    parsed
}

fn parse_presented_run(value: &Value, thread_id: &str) -> Option<PresentedRunRow> {
    let raw = value.get(PRESENTED_RUN_FIELD)?;
    if raw.is_null() {
        return None;
    }
    if !raw.is_object() {
        return None;
    }
    let run_id = raw.get(RUN_ID_FIELD).and_then(Value::as_str)?.to_string();
    let status = raw.get(STATUS_FIELD).and_then(Value::as_str)?.to_string();
    Some(PresentedRunRow {
        run_id,
        status,
        requested_at: parse_time_field(raw, REQUESTED_AT_FIELD, thread_id),
        started_at: parse_time_field(raw, STARTED_AT_FIELD, thread_id),
        completed_at: parse_time_field(raw, COMPLETED_AT_FIELD, thread_id),
    })
}

fn parse_pending_request(value: &Value, thread_id: &str) -> Option<PendingRequestRow> {
    let raw = value.get(PENDING_REQUEST_FIELD)?;
    if raw.is_null() {
        return None;
    }
    if !raw.is_object() {
        return None;
    }
    let request_id = raw
        .get(REQUEST_ID_FIELD)
        .and_then(Value::as_str)?
        .to_string();
    let kind = raw.get(KIND_FIELD).and_then(Value::as_str)?.to_string();
    Some(PendingRequestRow {
        request_id,
        kind,
        created_at: parse_time_field(raw, CREATED_AT_FIELD, thread_id),
    })
}

fn parse_server_visit_time(value: &Value, thread_id: &str) -> ServerVisitTime {
    let Some(raw) = value.get(LAST_VISITED_AT_FIELD) else {
        return ServerVisitTime::Absent;
    };
    if raw.is_null() {
        return ServerVisitTime::Value(None);
    }
    let parsed = raw.as_str().and_then(parse_time);
    if parsed.is_none() {
        log_invalid_thread_time(thread_id);
    }
    ServerVisitTime::Value(parsed)
}

fn log_invalid_thread_time(thread_id: &str) {
    crate::app_log_writer::log_event(INVALID_THREAD_TIME_LOG_EVENT, &[("thread_id", thread_id)]);
}

fn text_field(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn b16_catalog_rows_and_projection_title_are_plain_data() {
        let value = json!({
            "id": "t9",
            "project_id": "p9",
            "title": "Nine",
            "provider": "local-acp",
            "created_at": "2027-01-01T00:00:00Z",
            "last_person_message_at": "2027-01-01T00:05:00Z",
        });
        let row = thread_row(&value).expect("thread row");
        assert_eq!(row.thread_id, "t9");
        assert_eq!(row.project_id, "p9");
        assert_eq!(row.title, "Nine");
        assert_eq!(row.provider, "local-acp");
        assert_eq!(row.created_at, parse_time("2027-01-01T00:00:00Z"));
        assert_eq!(
            row.last_person_message_at,
            parse_time("2027-01-01T00:05:00Z")
        );
        let without_time =
            thread_row(&json!({"id": "t8", "project_id": "p9"})).expect("thread row without time");
        assert_eq!(without_time.last_person_message_at, None);
        assert_eq!(without_time.created_at, None);
        let project = project_row(&json!({"id": "p9", "title": "Nine", "updated_at": "t"}))
            .expect("project row");
        assert_eq!(project.updated_at, None);
        let valid = project_row(
            &json!({"id": "p9", "title": "Nine", "updated_at": "2027-01-01T00:00:00Z"}),
        )
        .expect("valid project row");
        assert_eq!(valid.updated_at, parse_time("2027-01-01T00:00:00Z"));
        assert!(thread_row(&json!({"title": "No id"})).is_none());
    }

    #[test]
    fn w4_catalog_adapter_parses_times_and_ignores_a_wrong_person_time() {
        let wrong = thread_row(&json!({
            "id": "t-wrong",
            "project_id": "p1",
            "created_at": "2027-01-01T10:00:00Z",
            "last_person_message_at": "x",
        }))
        .expect("thread row");
        assert_eq!(wrong.last_person_message_at, None);
        assert_eq!(wrong.activity_time(), parse_time("2027-01-01T10:00:00Z"));
        let fraction = thread_row(&json!({
            "id": "t-fraction",
            "project_id": "p1",
            "created_at": "2027-01-01T10:00:00Z",
            "last_person_message_at": "2027-01-01T10:00:00.5Z",
        }))
        .expect("fraction row");
        assert_eq!(
            fraction.activity_time(),
            parse_time("2027-01-01T10:00:00.5Z")
        );
        let offset = thread_row(&json!({
            "id": "t-offset",
            "project_id": "p1",
            "created_at": "2027-01-01T11:00:00+01:00",
        }))
        .expect("offset row");
        assert_eq!(offset.activity_time(), parse_time("2027-01-01T10:00:00Z"));
    }

    #[test]
    fn b7_b8_extended_row_fields_parse_and_bad_times_give_no_value() {
        let value = json!({
            "id": "t9",
            "project_id": "p9",
            "title": "Nine",
            "created_at": "2027-01-01T00:00:00Z",
            "updated_at": "2027-01-01T00:01:00Z",
            "last_person_message_at": "2027-01-01T00:02:00Z",
            "revived_at": "2027-01-01T00:03:00Z",
            "presented_run": {
                "run_id": "r1",
                "status": "running",
                "requested_at": "2027-01-01T00:04:00Z",
                "started_at": "2027-01-01T00:05:00Z",
                "completed_at": null
            },
            "pending_request": {
                "request_id": "q1",
                "kind": "command",
                "created_at": "2027-01-01T00:06:00Z"
            },
            "last_visited_at": "2027-01-01T00:07:00Z"
        });
        let row = thread_row(&value).expect("thread row");
        assert_eq!(row.updated_at, parse_time("2027-01-01T00:01:00Z"));
        assert_eq!(row.revived_at, parse_time("2027-01-01T00:03:00Z"));
        let run = row.presented_run.expect("run");
        assert_eq!(run.run_id, "r1");
        assert_eq!(run.status, "running");
        assert_eq!(run.requested_at, parse_time("2027-01-01T00:04:00Z"));
        assert_eq!(run.started_at, parse_time("2027-01-01T00:05:00Z"));
        assert_eq!(run.completed_at, None);
        let request = row.pending_request.expect("request");
        assert_eq!(request.request_id, "q1");
        assert_eq!(request.kind, "command");
        assert_eq!(request.created_at, parse_time("2027-01-01T00:06:00Z"));
        assert_eq!(
            row.last_visited_at,
            ServerVisitTime::Value(parse_time("2027-01-01T00:07:00Z"))
        );
    }

    #[test]
    fn b7_b8_absent_null_and_wrong_extended_values_give_no_value() {
        let absent = thread_row(&json!({"id": "t8"})).expect("row");
        assert_eq!(absent.last_visited_at, ServerVisitTime::Absent);
        let null_visit = thread_row(&json!({"id": "t8", "last_visited_at": null})).expect("row");
        assert_eq!(null_visit.last_visited_at, ServerVisitTime::Value(None));
        let wrong = thread_row(&json!({
            "id": "t7",
            "updated_at": "bad",
            "revived_at": 7,
            "presented_run": {"run_id": "r1", "status": "running", "started_at": "bad"},
            "pending_request": {"request_id": "q1", "kind": "command", "created_at": "bad"},
            "last_visited_at": "bad"
        }))
        .expect("row");
        assert_eq!(wrong.updated_at, None);
        assert_eq!(wrong.revived_at, None);
        assert_eq!(wrong.presented_run.expect("run").started_at, None);
        assert_eq!(wrong.pending_request.expect("request").created_at, None);
        assert_eq!(wrong.last_visited_at, ServerVisitTime::Value(None));
    }

    #[test]
    fn j3_removed_thread_ids_tracks_only_thread_removed_not_archived() {
        use raktar_wire::{
            CATALOG_CHANGE_THREAD_CHANGED, CatalogChange, CatalogLocation, CatalogUpdate,
        };
        let removed = CatalogStreamEvent::Update(CatalogUpdate {
            cursor: 10,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
                location: Some(CatalogLocation::Active),
                record: None,
                id: Some("t-gone".to_string()),
            }),
        });
        assert_eq!(removed_thread_ids(&removed), vec!["t-gone".to_string()]);
        let archived = CatalogStreamEvent::Update(CatalogUpdate {
            cursor: 11,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
                location: Some(CatalogLocation::Archived),
                record: Some(json!({"id": "t-arch", "project_id": "p1", "title": "Arch"})),
                id: Some("t-arch".to_string()),
            }),
        });
        assert!(removed_thread_ids(&archived).is_empty());
    }
}
