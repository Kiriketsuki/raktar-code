//! Pure model of the queued message list of spec 10 B23, 04 B117 and 13 B48.

use std::collections::HashSet;
use std::fmt;

use serde_json::Value;

use crate::thread_status::STATUS_QUEUED;

const RUNS_FIELD: &str = "runs";
const RUN_ID_FIELD: &str = "run_id";
const ORDINAL_FIELD: &str = "ordinal";
const STATUS_FIELD: &str = "status";
const ON_HOLD_FIELD: &str = "on_hold";
const QUEUED_MESSAGE_FIELD: &str = "queued_message";
const MESSAGE_ID_FIELD: &str = "message_id";
const MAKER_FIELD: &str = "maker";
const TEXT_FIELD: &str = "text";
const CREATED_AT_FIELD: &str = "created_at";
const DEFAULT_MAKER: &str = "user";
const MISSING_ORDINAL: u64 = u64::MAX;
const REDACTED_DEBUG: &str = "[redacted]";

/// One queued message derived from a run record with status `queued`.
#[derive(Clone, PartialEq, Eq)]
pub struct QueuedMessageRow {
    pub run_id: String,
    pub ordinal: u64,
    pub message_id: String,
    pub maker: String,
    pub text: String,
    pub created_at: Option<String>,
    pub on_hold: bool,
}

impl QueuedMessageRow {
    /// Spec 13 B48: a message on hold shows no mark.
    pub const fn shows_hold_mark(&self) -> bool {
        false
    }
}

impl fmt::Debug for QueuedMessageRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueuedMessageRow")
            .field("run_id", &self.run_id)
            .field("ordinal", &self.ordinal)
            .field("message_id", &self.message_id)
            .field("maker", &self.maker)
            .field("text", &REDACTED_DEBUG)
            .field("created_at", &self.created_at)
            .field("on_hold", &self.on_hold)
            .finish()
    }
}

/// Focus destination after removing a queued message with the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveFocusChoice {
    QueueRow(String),
    Composer,
}

/// Extract queued messages from a thread projection in server queue order.
///
/// The order follows each run's server ordinal, never message timestamp or id.
pub fn queued_messages_from_projection(projection: Option<&Value>) -> Vec<QueuedMessageRow> {
    let Some(runs) = projection
        .and_then(|value| value.get(RUNS_FIELD))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    queued_messages_from_runs(runs)
}

/// Extract queued messages from a slice of run records in server queue order.
pub fn queued_messages_from_runs(runs: &[Value]) -> Vec<QueuedMessageRow> {
    let mut indexed: Vec<(usize, QueuedMessageRow)> = runs
        .iter()
        .enumerate()
        .filter_map(|(position, run)| row_from_run(run).map(|row| (position, row)))
        .collect();
    indexed.sort_by_key(|(position, row)| (row.ordinal, *position));
    indexed.into_iter().map(|(_, row)| row).collect()
}

/// Choose keyboard focus after removing a queued row: next row, else previous, else composer.
pub fn focus_after_remove(
    old_run_ids: &[String],
    removed_run_id: &str,
    new_run_ids: &[String],
) -> RemoveFocusChoice {
    let remaining: HashSet<&str> = new_run_ids.iter().map(String::as_str).collect();
    let Some(removed_index) = old_run_ids.iter().position(|id| id == removed_run_id) else {
        return new_run_ids
            .first()
            .cloned()
            .map(RemoveFocusChoice::QueueRow)
            .unwrap_or(RemoveFocusChoice::Composer);
    };
    if let Some(after) = old_run_ids.get(removed_index.saturating_add(1)..)
        && let Some(next_id) = after.iter().find(|id| remaining.contains(id.as_str()))
    {
        return RemoveFocusChoice::QueueRow(next_id.clone());
    }
    if let Some(before) = old_run_ids.get(..removed_index)
        && let Some(prev_id) = before
            .iter()
            .rev()
            .find(|id| remaining.contains(id.as_str()))
    {
        return RemoveFocusChoice::QueueRow(prev_id.clone());
    }
    RemoveFocusChoice::Composer
}

fn row_from_run(run: &Value) -> Option<QueuedMessageRow> {
    if text_field(run, STATUS_FIELD) != Some(STATUS_QUEUED) {
        return None;
    }
    let run_id = text_field(run, RUN_ID_FIELD)?;
    if run_id.trim().is_empty() {
        return None;
    }
    let queued = run.get(QUEUED_MESSAGE_FIELD)?.as_object()?;
    let message_id = queued.get(MESSAGE_ID_FIELD)?.as_str()?;
    let text = queued.get(TEXT_FIELD)?.as_str()?;
    let maker = queued
        .get(MAKER_FIELD)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(DEFAULT_MAKER);
    let created_at = queued
        .get(CREATED_AT_FIELD)
        .and_then(Value::as_str)
        .map(str::to_string);
    let ordinal = run
        .get(ORDINAL_FIELD)
        .and_then(Value::as_u64)
        .unwrap_or(MISSING_ORDINAL);
    let on_hold = run
        .get(ON_HOLD_FIELD)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(QueuedMessageRow {
        run_id: run_id.to_string(),
        ordinal,
        message_id: message_id.to_string(),
        maker: maker.to_string(),
        text: text.to_string(),
        created_at,
        on_hold,
    })
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "queue_model_tests.rs"]
mod tests;
