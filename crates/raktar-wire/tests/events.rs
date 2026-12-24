use raktar_wire::{THREAD_CAPABILITIES_UPDATED_EVENT, THREAD_EVENT_TYPES};

#[test]
fn thread_capabilities_updated_event_is_exported_and_listed() {
    assert_eq!(
        THREAD_CAPABILITIES_UPDATED_EVENT,
        "thread.capabilities_updated"
    );
    assert!(
        THREAD_EVENT_TYPES.contains(&THREAD_CAPABILITIES_UPDATED_EVENT),
        "thread event list is missing: {THREAD_CAPABILITIES_UPDATED_EVENT}"
    );
}
