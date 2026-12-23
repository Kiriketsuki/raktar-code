//! Plain thread view data that the main window shares with the timeline.

use std::sync::Arc;

use raktar_client::{ThreadNote, ThreadPhase};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadFailure {
    pub cause: String,
}

#[derive(Debug, Clone)]
pub struct ItemOverride {
    pub item_id: String,
    pub item: Value,
}

#[derive(Debug, Clone)]
pub struct ThreadData {
    pub thread_id: String,
    pub revision: u64,
    pub phase: ThreadPhase,
    pub has_projection: bool,
    pub failure: Option<ThreadFailure>,
    pub absent: bool,
    pub title: Option<String>,
    pub note: Option<ThreadNote>,
    pub projection: Option<Arc<Value>>,
    pub item_override: Option<Arc<ItemOverride>>,
}

impl PartialEq for ThreadData {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.thread_id == other.thread_id
            && self.phase == other.phase
            && self.has_projection == other.has_projection
            && self.failure == other.failure
            && self.absent == other.absent
            && self.title == other.title
            && self.note == other.note
    }
}

impl Eq for ThreadData {}

impl ThreadData {
    pub fn content(&self) -> Option<&Value> {
        self.projection.as_deref()
    }
}
