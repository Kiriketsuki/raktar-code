//! Catalog change type and thread event type constants visible to clients.

/// Catalog change type of a project full row. A build choice of Raktar Code.
pub const CATALOG_CHANGE_PROJECT_CHANGED: &str = "project-changed";
/// Catalog change type of a project removal. A build choice of Raktar Code.
pub const CATALOG_CHANGE_PROJECT_REMOVED: &str = "project-removed";
/// Catalog change type of a thread full row. A build choice of Raktar Code.
pub const CATALOG_CHANGE_THREAD_CHANGED: &str = "thread-changed";
/// Catalog change type of a thread removal. A build choice of Raktar Code.
pub const CATALOG_CHANGE_THREAD_REMOVED: &str = "thread-removed";
/// Field name of the row id in a catalog change and its record.
pub const CATALOG_ROW_ID_FIELD: &str = "id";
/// Thread event type that marks the thread deleted.
pub const THREAD_DELETED_EVENT: &str = "thread.deleted";
/// Thread event type that marks the thread renamed.
pub const THREAD_RENAMED_EVENT: &str = "thread.renamed";
/// Thread event type that marks the thread retired.
pub const THREAD_RETIRED_EVENT: &str = "thread.retired";
/// Thread event type that marks one change of an activity item.
pub const ACTIVITY_ITEM_CHANGED_EVENT: &str = "activity_item.changed";
/// Thread event types that a client knows and keeps in order.
pub const THREAD_EVENT_TYPES: [&str; 4] = [
    THREAD_DELETED_EVENT,
    THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT,
    ACTIVITY_ITEM_CHANGED_EVENT,
];
