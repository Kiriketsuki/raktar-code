//! Pure notice of a failed run under the top bar of spec 13 B47.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::stop_texts;
use crate::thread_status::ThreadStatus;

pub const RUN_FAILURE_REASON_MAX_CHARS: usize = 160;
const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
const RUN_ID_FIELD: &str = "run_id";
const ORDINAL_FIELD: &str = "ordinal";
const STATUS_FIELD: &str = "status";
const TYPE_FIELD: &str = "type";
const BODY_FIELD: &str = "body";
const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const ITEM_TYPE_ERROR: &str = "error";
const STATUS_FAILED: &str = "failed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentedRunRef<'a> {
    pub run_id: &'a str,
    pub status: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFailureNotice {
    pub id: &'static str,
    pub run_id: String,
    pub text: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFailureNoticeModel {
    closed_runs: BTreeSet<String>,
}

impl RunFailureNoticeModel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The notice for the presented run or the failed run before a waiting queue.
    pub fn notice(
        &self,
        presented: Option<PresentedRunRef<'_>>,
        projection: Option<&Value>,
    ) -> Option<RunFailureNotice> {
        let presented = presented?;
        let status = ThreadStatus::from_run_status(presented.status)?;
        let runs = projection_runs(projection);
        let items = projection_items(projection);
        let failed_run_id = failed_run_id(presented, status, runs)?;
        if self.closed_runs.contains(&failed_run_id) {
            return None;
        }
        let reason = error_reason(items, &failed_run_id);
        let text = stop_texts::run_failure_text(reason.as_deref());
        Some(RunFailureNotice {
            id: stop_texts::RUN_FAILURE_NOTICE_ID,
            run_id: failed_run_id,
            text,
            reason,
        })
    }

    /// Close one failed run until the app quits.
    pub fn close(&mut self, run_id: &str) {
        self.closed_runs.insert(run_id.to_string());
    }

    pub fn is_closed(&self, run_id: &str) -> bool {
        self.closed_runs.contains(run_id)
    }
}

fn projection_runs(projection: Option<&Value>) -> &[Value] {
    projection
        .and_then(|value| value.get(RUNS_FIELD))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn projection_items(projection: Option<&Value>) -> &[Value] {
    projection
        .and_then(|value| value.get(ITEMS_FIELD))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn failed_run_id(
    presented: PresentedRunRef<'_>,
    status: ThreadStatus,
    runs: &[Value],
) -> Option<String> {
    if status == ThreadStatus::Failed {
        return Some(presented.run_id.to_string());
    }
    if status != ThreadStatus::Queued {
        return None;
    }
    let ordinal = runs.iter().find_map(|run| {
        (text_field(run, RUN_ID_FIELD) == Some(presented.run_id))
            .then(|| run.get(ORDINAL_FIELD).and_then(Value::as_u64))
            .flatten()
    })?;
    runs.iter()
        .filter(|run| text_field(run, STATUS_FIELD) == Some(STATUS_FAILED))
        .filter(|run| {
            run.get(ORDINAL_FIELD)
                .and_then(Value::as_u64)
                .is_some_and(|failed_ordinal| failed_ordinal < ordinal)
        })
        .max_by_key(|run| run.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0))
        .and_then(|run| text_field(run, RUN_ID_FIELD))
        .map(str::to_string)
}

fn error_reason(items: &[Value], run_id: &str) -> Option<String> {
    let item = items.iter().find(|item| {
        text_field(item, TYPE_FIELD) == Some(ITEM_TYPE_ERROR)
            && text_field(item, RUN_ID_FIELD) == Some(run_id)
    })?;
    let body = item.get(BODY_FIELD)?;
    let tag = text_field(body, TAG_FIELD)
        .map(str::trim)
        .unwrap_or_default();
    let message = text_field(body, MESSAGE_FIELD)
        .map(str::trim)
        .unwrap_or_default();
    let reason = match (tag.is_empty(), message.is_empty()) {
        (false, false) => format!("{tag}: {message}"),
        (false, true) => tag.to_string(),
        (true, false) => message.to_string(),
        (true, true) => return None,
    };
    Some(cut_plain_text(&reason, RUN_FAILURE_REASON_MAX_CHARS))
}

/// Cut a long reason to the plain text limit.
pub fn cut_plain_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let cut: String = text.chars().take(max_chars).collect();
    format!("{cut}...")
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "run_failure_notice_tests.rs"]
mod tests;
