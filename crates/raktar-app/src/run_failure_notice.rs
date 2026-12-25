//! Pure notice of a failed run under the top bar of spec 13 B47.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::Value;

use crate::control_pictures::control_pictures;
use crate::run_failure_texts as texts;
use crate::thread_status::ThreadStatus;
use crate::timeline_folds::run_value_started;
use crate::tool_row_texts::error_label;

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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RunFailureKey {
    thread_id: String,
    run_id: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RunFailureNotice {
    pub id: &'static str,
    pub thread_id: String,
    pub run_id: String,
    pub text: String,
    pub display: String,
    pub reason: Option<String>,
}

impl fmt::Debug for RunFailureNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print raw failure reasons in debug output.
        formatter
            .debug_struct("RunFailureNotice")
            .field("id", &self.id)
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text_len", &self.text.len())
            .field("has_reason", &self.reason.is_some())
            .field("reason_len", &self.reason.as_ref().map(String::len))
            .finish()
    }
}

#[derive(Clone)]
struct CachedFailureNotice {
    thread_id: String,
    revision: u64,
    presented_run_id: String,
    presented_status: String,
    failed_run_id: String,
    error_item: Option<Value>,
    notice: RunFailureNotice,
}

#[derive(Clone, Default)]
pub struct RunFailureNoticeModel {
    closed: BTreeSet<RunFailureKey>,
    cache: Option<CachedFailureNotice>,
    #[cfg(test)]
    builds: usize,
}

impl RunFailureNoticeModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn notice(
        &mut self,
        thread_id: &str,
        revision: u64,
        presented: Option<PresentedRunRef<'_>>,
        projection: Option<&Value>,
    ) -> Option<RunFailureNotice> {
        let presented = presented?;
        let status = ThreadStatus::from_run_status(presented.status)?;
        let runs = projection_array(projection, RUNS_FIELD);
        let items = projection_array(projection, ITEMS_FIELD);
        let failed_run_id = failed_run_id(presented, status, runs)?;
        let item = error_item(items, &failed_run_id);
        let key = RunFailureKey {
            thread_id: thread_id.to_string(),
            run_id: failed_run_id.clone(),
        };
        if self.closed.contains(&key) {
            return None;
        }
        if let Some(cached) =
            self.cached_notice_if_fresh(thread_id, revision, presented, &failed_run_id, item)
        {
            return Some(cached);
        }
        Some(self.build_and_cache_notice(thread_id, revision, presented, failed_run_id, item))
    }

    fn cached_notice_if_fresh(
        &self,
        thread_id: &str,
        revision: u64,
        presented: PresentedRunRef<'_>,
        failed_run_id: &str,
        item: Option<&Value>,
    ) -> Option<RunFailureNotice> {
        let cached = self.cache.as_ref()?;
        let fresh = cached.thread_id == thread_id
            && cached.revision == revision
            && cached.presented_run_id == presented.run_id
            && cached.presented_status == presented.status
            && cached.failed_run_id == failed_run_id
            && cached.error_item.as_ref() == item;
        fresh.then(|| cached.notice.clone())
    }

    fn build_and_cache_notice(
        &mut self,
        thread_id: &str,
        revision: u64,
        presented: PresentedRunRef<'_>,
        failed_run_id: String,
        item: Option<&Value>,
    ) -> RunFailureNotice {
        let reason = error_reason(item);
        let text = texts::notice_text(reason.as_deref());
        let display = texts::display_text(&text);
        let notice = RunFailureNotice {
            id: texts::NOTICE_ID,
            thread_id: thread_id.to_string(),
            run_id: failed_run_id.clone(),
            text,
            display,
            reason,
        };
        #[cfg(test)]
        {
            self.builds += 1;
        }
        self.cache = Some(CachedFailureNotice {
            thread_id: thread_id.to_string(),
            revision,
            presented_run_id: presented.run_id.to_string(),
            presented_status: presented.status.to_string(),
            failed_run_id,
            error_item: item.cloned(),
            notice: notice.clone(),
        });
        notice
    }

    pub fn close(&mut self, thread_id: &str, run_id: &str) {
        self.closed.insert(RunFailureKey {
            thread_id: thread_id.to_string(),
            run_id: run_id.to_string(),
        });
    }

    pub fn is_closed(&self, thread_id: &str, run_id: &str) -> bool {
        self.closed.contains(&RunFailureKey {
            thread_id: thread_id.to_string(),
            run_id: run_id.to_string(),
        })
    }

    #[cfg(test)]
    pub fn builds(&self) -> usize {
        self.builds
    }
}

fn projection_array<'a>(projection: Option<&'a Value>, field: &str) -> &'a [Value] {
    projection
        .and_then(|value| value.get(field))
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
            .then(|| run_ordinal(run))
            .flatten()
    })?;
    // The newest started run before the queued one decides, so a later start clears an old failure.
    runs.iter()
        .filter_map(|run| run_ordinal(run).map(|earlier| (earlier, run)))
        .filter(|(earlier, run)| *earlier < ordinal && run_value_started(run))
        .max_by_key(|(earlier, _)| *earlier)
        .filter(|(_, run)| text_field(run, STATUS_FIELD) == Some(STATUS_FAILED))
        .and_then(|(_, run)| text_field(run, RUN_ID_FIELD))
        .map(str::to_string)
}

fn run_ordinal(run: &Value) -> Option<u64> {
    run.get(ORDINAL_FIELD).and_then(Value::as_u64)
}

fn error_item<'a>(items: &'a [Value], run_id: &str) -> Option<&'a Value> {
    items.iter().rev().find(|item| {
        text_field(item, TYPE_FIELD) == Some(ITEM_TYPE_ERROR)
            && text_field(item, RUN_ID_FIELD) == Some(run_id)
    })
}

fn error_reason(item: Option<&Value>) -> Option<String> {
    let item = item?;
    let body = item.get(BODY_FIELD)?;
    let tag = text_field(body, TAG_FIELD).map(str::trim).unwrap_or("");
    let message = text_field(body, MESSAGE_FIELD).map(str::trim).unwrap_or("");
    let label = (!tag.is_empty()).then(|| error_label(tag));
    let reason = match (label, message.is_empty()) {
        (Some(label), false) => format!("{label}{}{message}", texts::SEPARATOR),
        (Some(label), true) => label.to_string(),
        (None, false) => message.to_string(),
        (None, true) => return None,
    };
    Some(one_line_plain(&control_pictures(&reason)))
}

fn one_line_plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "run_failure_notice_tests.rs"]
mod tests;
