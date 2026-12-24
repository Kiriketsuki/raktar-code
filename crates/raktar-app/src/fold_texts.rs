//! Texts and count table of the timeline folds of spec 11 B18, B19 and B78.

use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use crate::thread_status::{STATUS_CANCELLED, STATUS_FAILED, STATUS_INTERRUPTED};
use crate::tool_row_texts as texts;

pub const FOLD_KIND_GROUP: &str = "group";
pub const FOLD_KIND_RUN: &str = "run";
pub const FOLD_KIND_SPLIT: &str = "split";
pub const FOLD_KIND_CUT: &str = "cut";
pub const KEY_PREFIX: &str = "fold";
pub const CUT_WORK_LABEL: &str = "Work cut by a message";
const KEY_SEPARATOR: &str = ":";
const COUNT_SEPARATOR: &str = ", ";
const STARTED_AT_FIELD: &str = "started_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
const RUN_FAILED_WORD: &str = "Run failed";
const RUN_CANCELLED_WORD: &str = "Run cancelled";
const RUN_ENDED_WORD: &str = "Run ended";
const SPLIT_WORKED_WORD: &str = "Worked";
const DURATION_JOINER: &str = " after ";
const SPLIT_DURATION_JOINER: &str = " for ";
const UNKNOWN_COUNT_WIRE: &str = "other_tool";

pub struct CountWords {
    pub wire: &'static str,
    pub one: &'static str,
    pub many: &'static str,
}

pub const COUNT_WORDS: [CountWords; 8] = [
    CountWords {
        wire: "command",
        one: "command",
        many: "commands",
    },
    CountWords {
        wire: "file_read",
        one: "file read",
        many: "file reads",
    },
    CountWords {
        wire: "file_change",
        one: "file change",
        many: "file changes",
    },
    CountWords {
        wire: "search",
        one: "search",
        many: "searches",
    },
    CountWords {
        wire: "web_search",
        one: "web search",
        many: "web searches",
    },
    CountWords {
        wire: "other_tool",
        one: "tool call",
        many: "tool calls",
    },
    CountWords {
        wire: "reasoning",
        one: "thought",
        many: "thoughts",
    },
    CountWords {
        wire: "request",
        one: "request",
        many: "requests",
    },
];

pub fn fold_key(kind: &str, run_id: &str, first_item: &str) -> String {
    [KEY_PREFIX, kind, run_id, first_item].join(KEY_SEPARATOR)
}

pub fn run_key(run_id: &str) -> String {
    [KEY_PREFIX, FOLD_KIND_RUN, run_id].join(KEY_SEPARATOR)
}

pub fn split_run_key(run_id: &str, message_id: &str) -> String {
    fold_key(FOLD_KIND_SPLIT, run_id, message_id)
}

pub fn cut_work_key(run_id: &str, attempt_id: &str) -> String {
    fold_key(FOLD_KIND_CUT, run_id, attempt_id)
}

pub fn count_words(wire: &str, count: usize) -> &'static str {
    let normalized = normalize_wire(wire);
    let Some(row) = COUNT_WORDS.iter().find(|row| row.wire == normalized) else {
        return "tool calls";
    };
    if count == 1 { row.one } else { row.many }
}

pub fn fold_counts_label(types: &[&str]) -> String {
    let mut parts = Vec::new();
    for row in &COUNT_WORDS {
        let count = types
            .iter()
            .filter(|wire| normalize_wire(wire) == row.wire)
            .count();
        if count > 0 {
            let word = if count == 1 { row.one } else { row.many };
            parts.push(format!("{count} {word}"));
        }
    }
    parts.join(COUNT_SEPARATOR)
}

fn normalize_wire(wire: &str) -> &str {
    if COUNT_WORDS.iter().any(|row| row.wire == wire) {
        wire
    } else {
        UNKNOWN_COUNT_WIRE
    }
}

pub fn run_duration_seconds(run: &Value) -> Option<u64> {
    let start = run.get(STARTED_AT_FIELD).and_then(parse_seconds);
    let end = run.get(COMPLETED_AT_FIELD).and_then(parse_seconds);
    duration_between_seconds(start, end)
}

pub fn parse_timestamp_seconds(text: &str) -> Option<i64> {
    text.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

pub fn duration_between_seconds(start: Option<i64>, end: Option<i64>) -> Option<u64> {
    let start = start?;
    let end = end?;
    if end < start {
        return None;
    }
    u64::try_from(end - start).ok()
}

fn parse_seconds(value: &Value) -> Option<i64> {
    value.as_str().and_then(parse_timestamp_seconds)
}

pub fn ended_run_label(status: &str, stopped_by: Option<&str>, duration: Option<u64>) -> String {
    let base = match status {
        STATUS_INTERRUPTED => texts::interrupted_label(stopped_by),
        STATUS_FAILED => RUN_FAILED_WORD,
        STATUS_CANCELLED => RUN_CANCELLED_WORD,
        _ => RUN_ENDED_WORD,
    };
    match duration {
        Some(seconds) => format!(
            "{base}{DURATION_JOINER}{}",
            texts::duration_text(Duration::from_secs(seconds))
        ),
        None => base.to_string(),
    }
}

pub fn split_run_label(duration: Option<u64>) -> String {
    match duration {
        Some(seconds) => format!(
            "{SPLIT_WORKED_WORD}{SPLIT_DURATION_JOINER}{}",
            texts::duration_text(Duration::from_secs(seconds))
        ),
        None => SPLIT_WORKED_WORD.to_string(),
    }
}
