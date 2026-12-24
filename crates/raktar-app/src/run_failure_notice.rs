//! Pure notice of a failed run under the top bar of spec 13 B47.

use std::collections::BTreeSet;
use std::fmt;

use serde_json::Value;

use crate::control_pictures::control_pictures;
use crate::run_failure_texts as texts;
use crate::thread_status::ThreadStatus;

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
}

impl fmt::Debug for RunFailureNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RunFailureNotice")
            .field("id", &self.id)
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text_len", &self.text.len())
            .finish()
    }
}

#[derive(Debug, Clone)]
struct CachedFailureNotice {
    thread_id: String,
    presented_run_id: String,
    presented_status: String,
    projection: Option<usize>,
    notice: RunFailureNotice,
}

#[derive(Debug, Clone, Default)]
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
        presented: Option<PresentedRunRef<'_>>,
        projection: Option<&Value>,
    ) -> Option<RunFailureNotice> {
        let presented = presented?;
        let projection_ptr = projection.map(|value| value as *const Value as usize);
        if let Some(cached) = self.cache.as_ref()
            && cached.thread_id == thread_id
            && cached.presented_run_id == presented.run_id
            && cached.presented_status == presented.status
            && cached.projection == projection_ptr
        {
            let key = RunFailureKey {
                thread_id: cached.notice.thread_id.clone(),
                run_id: cached.notice.run_id.clone(),
            };
            if self.closed.contains(&key) {
                return None;
            }
            return Some(cached.notice.clone());
        }
        let status = ThreadStatus::from_run_status(presented.status)?;
        let runs = projection_array(projection, RUNS_FIELD);
        let items = projection_array(projection, ITEMS_FIELD);
        let failed_run_id = failed_run_id(presented, status, runs)?;
        let key = RunFailureKey {
            thread_id: thread_id.to_string(),
            run_id: failed_run_id.clone(),
        };
        if self.closed.contains(&key) {
            return None;
        }
        let reason = error_reason(items, &failed_run_id);
        let text = texts::notice_text(reason.as_deref());
        let display = texts::display_text(&text);
        let notice = RunFailureNotice {
            id: texts::NOTICE_ID,
            thread_id: thread_id.to_string(),
            run_id: failed_run_id,
            text,
            display,
        };
        #[cfg(test)]
        {
            self.builds += 1;
        }
        self.cache = Some(CachedFailureNotice {
            thread_id: thread_id.to_string(),
            presented_run_id: presented.run_id.to_string(),
            presented_status: presented.status.to_string(),
            projection: projection_ptr,
            notice: notice.clone(),
        });
        Some(notice)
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
            .then(|| run.get(ORDINAL_FIELD).and_then(Value::as_u64))
            .flatten()
    })?;
    runs.iter()
        .filter(|run| text_field(run, STATUS_FIELD) == Some(STATUS_FAILED))
        .filter(|run| {
            run.get(ORDINAL_FIELD)
                .and_then(Value::as_u64)
                .is_some_and(|failed| failed < ordinal)
        })
        .max_by_key(|run| run.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0))
        .and_then(|run| text_field(run, RUN_ID_FIELD))
        .map(str::to_string)
}

fn error_reason(items: &[Value], run_id: &str) -> Option<String> {
    let item = items.iter().rev().find(|item| {
        text_field(item, TYPE_FIELD) == Some(ITEM_TYPE_ERROR)
            && text_field(item, RUN_ID_FIELD) == Some(run_id)
    })?;
    let body = item.get(BODY_FIELD)?;
    let tag = text_field(body, TAG_FIELD).map(str::trim).unwrap_or("");
    let message = text_field(body, MESSAGE_FIELD).map(str::trim).unwrap_or("");
    let reason = match (tag.is_empty(), message.is_empty()) {
        (false, false) => format!("{tag}{}{message}", texts::SEPARATOR),
        (false, true) => tag.to_string(),
        (true, false) => message.to_string(),
        (true, true) => return None,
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
