#![allow(unused_imports, dead_code)]
pub use std::collections::BTreeSet;
pub use std::sync::Arc;
pub use std::time::Duration;

pub use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, TimeDisplay};
pub use raktar_app::route_view::{ItemOverride, ItemOverrides, ThreadData};
pub use raktar_app::timeline_follow::{
    FollowEvent, FollowMode, FollowState, KEPT_PLACE_LIMIT, KeptPlace, KeptPlaces,
};
pub use raktar_app::timeline_layout::{
    column_layout, shown_text_height, text_is_foldable, user_box_max_width,
};
pub use raktar_app::timeline_model::{COPY_FEEDBACK, ClipboardPort, TimelineModel};
pub use raktar_app::timeline_rows::{
    EarlyMessage, MessageRole, StatusMark, TimelineRow, shows_empty_note, timeline_rows,
};
pub use raktar_app::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};
pub use raktar_client::ThreadPhase;
pub use serde_json::{Value, json};

pub fn message(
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

pub fn run(id: &str, status: &str) -> Value {
    json!({"run_id": id, "thread_id": "t1", "ordinal": 1, "status": status})
}

pub fn thread_data(revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({"thread": {"thread_id": "t1"}, "runs": runs, "pending_requests": [], "items": items});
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

pub fn user_row(rows: &[TimelineRow]) -> &raktar_app::timeline_rows::MessageRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::User(message) => Some(message),
            _ => None,
        })
        .expect("user row")
}

pub fn messages(rows: &[TimelineRow]) -> Vec<&raktar_app::timeline_rows::MessageRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::User(message) | TimelineRow::Assistant(message) => Some(message),
            TimelineRow::Tool(_) | TimelineRow::Approval(_) | TimelineRow::Fold(_) => None,
        })
        .collect()
}

pub fn tool_rows(rows: &[TimelineRow]) -> Vec<&ToolRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect()
}

pub fn item(id: &str, run_id: &str, ordinal: u64, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

pub fn stand_in_time(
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

pub struct FakeClipboard {
    pub copied: Option<String>,
    pub fail: Option<String>,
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

pub fn model_with(data: ThreadData) -> TimelineModel {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}
