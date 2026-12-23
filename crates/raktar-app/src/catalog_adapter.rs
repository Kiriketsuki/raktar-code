//! Adapter from catalog wire rows to the plain route rows.

use jiff::Timestamp;
use raktar_wire::CATALOG_ROW_ID_FIELD;
use serde_json::Value;

use crate::catalog_data::{
    CREATED_AT_FIELD, LAST_PERSON_MESSAGE_AT_FIELD, ProjectRow, ThreadRow, UPDATED_AT_FIELD,
};

pub(crate) const ID_FIELD: &str = CATALOG_ROW_ID_FIELD;
pub(crate) const TITLE_FIELD: &str = "title";
const PROJECT_ID_FIELD: &str = "project_id";
const WORKSPACE_ROOT_FIELD: &str = "workspace_root";
const RETIRED_FIELD: &str = "retired";

pub(crate) fn project_row(value: &Value) -> Option<ProjectRow> {
    let project_id = value.get(ID_FIELD)?.as_str()?.to_string();
    Some(ProjectRow {
        project_id,
        title: text_field(value, TITLE_FIELD),
        workspace_root: text_field(value, WORKSPACE_ROOT_FIELD),
        updated_at: parse_time(&text_field(value, UPDATED_AT_FIELD)),
    })
}

pub(crate) fn thread_row(value: &Value) -> Option<ThreadRow> {
    let thread_id = value.get(ID_FIELD)?.as_str()?.to_string();
    let last_person_message_at = parse_last_person_message_at(value, &thread_id);
    Some(ThreadRow {
        thread_id,
        project_id: text_field(value, PROJECT_ID_FIELD),
        title: text_field(value, TITLE_FIELD),
        retired: value
            .get(RETIRED_FIELD)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        created_at: parse_time(&text_field(value, CREATED_AT_FIELD)),
        last_person_message_at,
    })
}

fn parse_time(text: &str) -> Option<Timestamp> {
    text.parse::<Timestamp>().ok()
}

fn parse_last_person_message_at(value: &Value, thread_id: &str) -> Option<Timestamp> {
    let raw = value.get(LAST_PERSON_MESSAGE_AT_FIELD)?;
    let parsed = raw.as_str().and_then(parse_time);
    if parsed.is_none() {
        log_invalid_thread_time(thread_id);
    }
    parsed
}

fn log_invalid_thread_time(thread_id: &str) {
    let line = format!("catalog thread time is not valid: thread_id={thread_id}\n");
    let _ = std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes());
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
            "created_at": "2027-01-01T00:00:00Z",
            "last_person_message_at": "2027-01-01T00:05:00Z",
        });
        let row = thread_row(&value).expect("thread row");
        assert_eq!(row.thread_id, "t9");
        assert_eq!(row.project_id, "p9");
        assert_eq!(row.title, "Nine");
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
}
