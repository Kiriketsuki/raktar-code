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
/// Thread event type that creates the thread.
pub const THREAD_CREATED_EVENT: &str = "thread.created";
/// Thread event type that marks the thread deleted.
pub const THREAD_DELETED_EVENT: &str = "thread.deleted";
/// Thread event type that marks the thread renamed.
pub const THREAD_RENAMED_EVENT: &str = "thread.renamed";
/// Thread event type that marks one change of the thread permission mode.
pub const THREAD_PERMISSION_MODE_SET_EVENT: &str = "thread.permission_mode_set";
/// Thread event type that marks one change of the last visit time.
pub const THREAD_VISITED_EVENT: &str = "thread.visited";
/// Thread event type that marks the thread retired.
pub const THREAD_RETIRED_EVENT: &str = "thread.retired";
/// Thread event type that marks the thread active again.
pub const THREAD_REACTIVATED_EVENT: &str = "thread.reactivated";
/// Thread event type that records the native conversation id of the thread.
pub const THREAD_CONVERSATION_EVENT: &str = "thread.conversation_opened";
/// Thread event type that records one update of the thread capabilities.
pub const THREAD_CAPABILITIES_UPDATED_EVENT: &str = "thread.capabilities_updated";
/// Thread event type that creates a run.
pub const RUN_CREATED_EVENT: &str = "run.created";
/// Thread event type that changes a run.
pub const RUN_UPDATED_EVENT: &str = "run.updated";
/// Thread event type that creates an attempt.
pub const ATTEMPT_CREATED_EVENT: &str = "attempt.created";
/// Thread event type that changes an attempt.
pub const ATTEMPT_UPDATED_EVENT: &str = "attempt.updated";
/// Thread event type of a pending approval request.
pub const APPROVAL_REQUEST_PENDING_EVENT: &str = "approval_request.pending";
/// Thread event type of the end of an approval request.
pub const APPROVAL_REQUEST_ENDED_EVENT: &str = "approval_request.ended";
/// Thread event type that marks one change of an activity item.
pub const ACTIVITY_ITEM_CHANGED_EVENT: &str = "activity_item.changed";
/// Thread event types that a client knows and keeps in order.
pub const THREAD_EVENT_TYPES: [&str; 16] = [
    THREAD_CREATED_EVENT,
    THREAD_DELETED_EVENT,
    THREAD_RENAMED_EVENT,
    THREAD_PERMISSION_MODE_SET_EVENT,
    THREAD_RETIRED_EVENT,
    THREAD_REACTIVATED_EVENT,
    THREAD_CONVERSATION_EVENT,
    RUN_CREATED_EVENT,
    RUN_UPDATED_EVENT,
    ATTEMPT_CREATED_EVENT,
    ATTEMPT_UPDATED_EVENT,
    APPROVAL_REQUEST_PENDING_EVENT,
    APPROVAL_REQUEST_ENDED_EVENT,
    ACTIVITY_ITEM_CHANGED_EVENT,
    THREAD_VISITED_EVENT,
    THREAD_CAPABILITIES_UPDATED_EVENT,
];
