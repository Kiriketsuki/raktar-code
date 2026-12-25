//! Plain thread view data that the main window shares with the timeline.

use std::collections::BTreeMap;
use std::sync::Arc;

use raktar_client::{ThreadNote, ThreadPhase};
use serde_json::Value;

pub(crate) const HAS_OLDER_ITEMS_FIELD: &str = "has_older_items";
pub(crate) const OLDER_PAGE_TOKEN_FIELD: &str = "older_page_token";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadFailure {
    pub cause: String,
}

#[derive(Debug, Clone)]
pub struct ItemOverride {
    pub item_id: String,
    pub item: Value,
}

#[derive(Debug, Clone, Default)]
pub struct ItemOverrides {
    items: BTreeMap<String, Arc<ItemOverride>>,
}

impl ItemOverrides {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, item: Arc<ItemOverride>) {
        self.items.insert(item.item_id.clone(), item);
    }

    pub fn get(&self, item_id: &str) -> Option<&Value> {
        self.items.get(item_id).map(|entry| &entry.item)
    }

    pub fn get_entry(&self, item_id: &str) -> Option<&Arc<ItemOverride>> {
        self.items.get(item_id)
    }

    pub fn entries(&self) -> impl Iterator<Item = (&String, &Arc<ItemOverride>)> {
        self.items.iter()
    }
}

#[derive(Debug, Clone)]
pub struct ThreadData {
    pub environment_id: Option<String>,
    pub thread_id: String,
    pub revision: u64,
    pub phase: ThreadPhase,
    pub has_projection: bool,
    pub failure: Option<ThreadFailure>,
    pub absent: bool,
    pub title: Option<String>,
    pub note: Option<ThreadNote>,
    pub projection: Option<Arc<Value>>,
    pub item_overrides: Option<Arc<ItemOverrides>>,
}

impl PartialEq for ThreadData {
    fn eq(&self, other: &Self) -> bool {
        self.environment_id == other.environment_id
            && self.revision == other.revision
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

    pub fn has_older_items(&self) -> bool {
        self.content()
            .and_then(|value| value.get(HAS_OLDER_ITEMS_FIELD))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn older_page_token(&self) -> Option<&str> {
        self.content()
            .and_then(|value| value.get(OLDER_PAGE_TOKEN_FIELD))
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
    }
}

/// Trim an optional environment identity and treat blank text as absent.
pub fn non_empty_identity(identity: Option<&str>) -> Option<&str> {
    identity.map(str::trim).filter(|value| !value.is_empty())
}

/// Decide whether stream data fits the window environment identity.
/// Same identity applies. Another identity is ignored.
/// Before the window knows an identity (spec 14 B147, B154, B157), data naming an
/// environment is ignored until the connection snapshot establishes that identity.
/// Untagged placeholders apply only while neither side knows an identity yet.
pub fn thread_data_fits_identity(
    current_identity: Option<&str>,
    data_identity: Option<&str>,
) -> bool {
    let current = non_empty_identity(current_identity);
    let data = non_empty_identity(data_identity);
    match (current, data) {
        (Some(current), Some(data)) => current == data,
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(environment_id: Option<&str>) -> ThreadData {
        ThreadData {
            environment_id: environment_id.map(str::to_string),
            thread_id: "t1".to_string(),
            revision: 1,
            phase: ThreadPhase::Live,
            has_projection: false,
            failure: None,
            absent: false,
            title: None,
            note: None,
            projection: None,
            item_overrides: None,
        }
    }

    #[test]
    fn b125_b147_b157_b161_thread_data_fits_identity_rule() {
        assert!(thread_data_fits_identity(Some("env-a"), Some("env-a")));
        assert!(!thread_data_fits_identity(Some("env-b"), Some("env-a")));
        assert!(!thread_data_fits_identity(Some("env-b"), None));
        assert!(!thread_data_fits_identity(Some("env-b"), Some("   ")));
        assert!(!thread_data_fits_identity(None, Some("env-a")));
        assert!(!thread_data_fits_identity(Some(""), Some("env-a")));
        assert!(thread_data_fits_identity(None, None));
        assert!(thread_data_fits_identity(Some(""), Some("  ")));
    }

    #[test]
    fn b122_thread_data_equality_checks_environment_id() {
        assert_eq!(sample(Some("env-a")), sample(Some("env-a")));
        assert_ne!(sample(Some("env-a")), sample(Some("env-b")));
        assert_ne!(sample(Some("env-a")), sample(None));
    }
}
