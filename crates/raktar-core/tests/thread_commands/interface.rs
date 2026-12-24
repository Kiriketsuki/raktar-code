use super::*;

#[test]
fn thread_event_types_and_stream_helpers_match_the_interface() {
    assert_eq!(THREAD_STREAM_PREFIX, "thread:");
    assert_eq!(thread_stream("abc"), "thread:abc");
    assert_eq!(THREAD_CREATED_EVENT, "thread.created");
    assert_eq!(THREAD_RENAMED_EVENT, "thread.renamed");
    assert_eq!(raktar_core::THREAD_VISITED_EVENT, "thread.visited");
    assert_eq!(THREAD_RETIRED_EVENT, "thread.retired");
    assert_eq!(THREAD_DELETED_EVENT, "thread.deleted");
    assert_eq!(
        raktar_core::THREAD_CAPABILITIES_UPDATED_EVENT,
        "thread.capabilities_updated"
    );
    assert_eq!(ACTIVITY_ITEM_CHANGED_EVENT, "activity_item.changed");
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_CREATED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_RENAMED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&raktar_core::THREAD_VISITED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_RETIRED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_DELETED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&raktar_core::THREAD_CAPABILITIES_UPDATED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&ACTIVITY_ITEM_CHANGED_EVENT));
    assert_eq!(THREAD_TITLE_MAX_CHARS, 1_000);
    assert_eq!(THREAD_MODEL_MAX_CHARS, 128);
    assert_eq!(PERMISSION_MODES.len(), 4);
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ASK_FIRST));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ACCEPT_EDITS));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ROUTINE_ACTIONS));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_UNRESTRICTED));
    assert_eq!(WORK_STYLES, [WORK_STYLE_PLAN_ONLY, WORK_STYLE_NORMAL]);
}
