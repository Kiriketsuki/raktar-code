//! Known activity item kinds and their unknown type log line of spec 11 B7.

use std::collections::BTreeSet;
use std::sync::Mutex;

use serde_json::Value;

const UNKNOWN_ITEM_TYPE: &str = "unknown";
const UNKNOWN_TIMELINE_ITEM_LOG_EVENT: &str = "unknown_timeline_item";
const TYPE_FIELD: &str = "type";

static UNKNOWN_ITEMS_LOGGED: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownItemType {
    Message,
    Reasoning,
    Error,
    Notice,
    Command,
    FileRead,
    FileChange,
    Search,
    WebSearch,
    OtherTool,
    Plan,
    ProposedPlan,
    Request,
    Tool,
    ApprovalRequest,
}

pub const KNOWN_ITEM_TYPES: [KnownItemType; 15] = [
    KnownItemType::Message,
    KnownItemType::Reasoning,
    KnownItemType::Error,
    KnownItemType::Notice,
    KnownItemType::Command,
    KnownItemType::FileRead,
    KnownItemType::FileChange,
    KnownItemType::Search,
    KnownItemType::WebSearch,
    KnownItemType::OtherTool,
    KnownItemType::Plan,
    KnownItemType::ProposedPlan,
    KnownItemType::Request,
    KnownItemType::Tool,
    KnownItemType::ApprovalRequest,
];

impl KnownItemType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Reasoning => "reasoning",
            Self::Error => "error",
            Self::Notice => "notice",
            Self::Command => "command",
            Self::FileRead => "file_read",
            Self::FileChange => "file_change",
            Self::Search => "search",
            Self::WebSearch => "web_search",
            Self::OtherTool => "other_tool",
            Self::Plan => "plan",
            Self::ProposedPlan => "proposed_plan",
            Self::Request => "request",
            Self::Tool => "tool",
            Self::ApprovalRequest => "approval_request",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        KNOWN_ITEM_TYPES
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

pub(crate) fn log_unknown_item_types(thread_id: &str, items: &[Value]) {
    for item in items {
        let item_type = item
            .get(TYPE_FIELD)
            .and_then(Value::as_str)
            .unwrap_or(UNKNOWN_ITEM_TYPE);
        if KnownItemType::from_wire(item_type).is_some() {
            continue;
        }
        let key = (thread_id.to_string(), item_type.to_string());
        let should_log = {
            let Ok(mut logged) = UNKNOWN_ITEMS_LOGGED.lock() else {
                return;
            };
            logged.insert(key)
        };
        if should_log {
            crate::app_log_writer::log_event(
                UNKNOWN_TIMELINE_ITEM_LOG_EVENT,
                &[("type", item_type), ("thread_id", thread_id)],
            );
        }
    }
}
