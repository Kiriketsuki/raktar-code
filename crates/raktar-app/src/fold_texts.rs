//! Texts and count table of the timeline folds of spec 11 B18, B19 and B78.

use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use crate::tool_row_texts as texts;

pub const FOLD_KIND_GROUP: &str = "group";
pub const FOLD_KIND_RUN: &str = "run";
const KEY_PREFIX: &str = "fold";
const KEY_SEPARATOR: &str = ":";
const COUNT_SEPARATOR: &str = ", ";
const STARTED_AT_FIELD: &str = "started_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
const STATUS_INTERRUPTED: &str = "interrupted";
const STATUS_FAILED: &str = "failed";
const STATUS_CANCELLED: &str = "cancelled";
const RUN_FAILED_WORD: &str = "Run failed";
const RUN_CANCELLED_WORD: &str = "Run cancelled";
const RUN_ENDED_WORD: &str = "Run ended";
const DURATION_JOINER: &str = " after ";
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
        wire: "error",
        one: "error",
        many: "errors",
    },
];

pub fn fold_key(kind: &str, run_id: &str, first_item: &str) -> String {
    [KEY_PREFIX, kind, run_id, first_item].join(KEY_SEPARATOR)
}

pub fn run_key(run_id: &str) -> String {
    [KEY_PREFIX, FOLD_KIND_RUN, run_id].join(KEY_SEPARATOR)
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
    let start = parse_seconds(run.get(STARTED_AT_FIELD)?)?;
    let end = parse_seconds(run.get(COMPLETED_AT_FIELD)?)?;
    if end < start {
        return None;
    }
    u64::try_from(end - start).ok()
}

fn parse_seconds(value: &Value) -> Option<i64> {
    let text = value.as_str()?;
    text.parse::<Timestamp>().ok().map(Timestamp::as_second)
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
