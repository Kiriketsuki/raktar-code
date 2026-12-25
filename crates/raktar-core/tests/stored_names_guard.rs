//! Guard test against unguarded renames or removals of stored event types and row kinds.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use raktar_core::binding_rules::{
    BINDING_RULE_KIND, BINDING_RULE_RESET_EVENT, BINDING_RULE_SAVED_EVENT,
};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, APPROVAL_REQUEST_ENDED_EVENT,
    APPROVAL_REQUEST_PENDING_EVENT, APPROVAL_REQUEST_RECORD_KIND, ATTEMPT_CREATED_EVENT,
    ATTEMPT_RECORD_KIND, ATTEMPT_UPDATED_EVENT, CoreError, DISPLAY_NAME_SET_EVENT, DecisionState,
    ENVIRONMENT_SETTING_KIND, LEGACY_DISPLAY_NAME_SET_EVENT, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, PENDING_REQUEST_MARK_RECORD_KIND, PROJECT_CREATED_EVENT,
    PROJECT_RECORD_KIND, PROVIDER_RECORD_KIND, PROVIDER_RECORD_SAVED_EVENT, RUN_CREATED_EVENT,
    RUN_RECORD_KIND, RUN_UPDATED_EVENT, SETTINGS_FILE_RESET_EVENT, STARTUP_REPORT_CHANGED_EVENT,
    STARTUP_REPORT_KIND, THREAD_CAPABILITIES_RECORD_KIND, THREAD_CAPABILITIES_UPDATED_EVENT,
    THREAD_CATALOG_RECORD_KIND, THREAD_CONVERSATION_EVENT, THREAD_CONVERSATION_RECORD_KIND,
    THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_PERMISSION_MODE_SET_EVENT,
    THREAD_REACTIVATED_EVENT, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT,
    THREAD_VISITED_EVENT, apply,
};
use raktar_messages::{Event, Value};

const RENAME_GUARD_NOTICE: &str = "old data needs a way to be read before changing or removing a stored name; add one line here for a new name";
const SRC_DIR_NAME: &str = "src";
const RUST_EXTENSION: &str = "rs";
const PUB_CONST_PREFIX: &str = "pub const ";
const STR_TYPE_MARKER: &str = ": &str =";
const EVENT_CONST_SUFFIX: &str = "_EVENT";
const KIND_CONST_SUFFIX: &str = "_KIND";

const NON_ROW_KIND_CONSTANTS: [&str; 7] = [
    "ANSWER_REQUEST_ACTION_KIND",
    "BINDING_PROBLEM_UNREADABLE_RULE_KIND",
    "EMERGENCY_STOP_ACTION_KIND",
    "RELEASE_WORKER_ACTION_KIND",
    "START_TURN_ACTION_KIND",
    "STEER_ACTION_KIND",
    "STOP_ACTION_KIND",
];

const STORED_EVENT_TYPES: [(&str, &str, &str); 25] = [
    (
        "ACTIVITY_ITEM_CHANGED_EVENT",
        ACTIVITY_ITEM_CHANGED_EVENT,
        "activity_item.changed",
    ),
    (
        "APPROVAL_REQUEST_ENDED_EVENT",
        APPROVAL_REQUEST_ENDED_EVENT,
        "approval_request.ended",
    ),
    (
        "APPROVAL_REQUEST_PENDING_EVENT",
        APPROVAL_REQUEST_PENDING_EVENT,
        "approval_request.pending",
    ),
    (
        "ATTEMPT_CREATED_EVENT",
        ATTEMPT_CREATED_EVENT,
        "attempt.created",
    ),
    (
        "ATTEMPT_UPDATED_EVENT",
        ATTEMPT_UPDATED_EVENT,
        "attempt.updated",
    ),
    (
        "BINDING_RULE_RESET_EVENT",
        BINDING_RULE_RESET_EVENT,
        "environment.binding_rule_reset",
    ),
    (
        "BINDING_RULE_SAVED_EVENT",
        BINDING_RULE_SAVED_EVENT,
        "environment.binding_rule_saved",
    ),
    (
        "DISPLAY_NAME_SET_EVENT",
        DISPLAY_NAME_SET_EVENT,
        "setting.display_name_set",
    ),
    (
        "LEGACY_DISPLAY_NAME_SET_EVENT",
        LEGACY_DISPLAY_NAME_SET_EVENT,
        "environment.display_name_set",
    ),
    (
        "LOCAL_AGENT_SETTINGS_SAVED_EVENT",
        LOCAL_AGENT_SETTINGS_SAVED_EVENT,
        "setting.local_agent_settings_saved",
    ),
    (
        "PROJECT_CREATED_EVENT",
        PROJECT_CREATED_EVENT,
        "project.created",
    ),
    (
        "PROVIDER_RECORD_SAVED_EVENT",
        PROVIDER_RECORD_SAVED_EVENT,
        "setting.provider_record_saved",
    ),
    ("RUN_CREATED_EVENT", RUN_CREATED_EVENT, "run.created"),
    ("RUN_UPDATED_EVENT", RUN_UPDATED_EVENT, "run.updated"),
    (
        "SETTINGS_FILE_RESET_EVENT",
        SETTINGS_FILE_RESET_EVENT,
        "setting.settings_file_reset",
    ),
    (
        "STARTUP_REPORT_CHANGED_EVENT",
        STARTUP_REPORT_CHANGED_EVENT,
        "environment.startup_report_changed",
    ),
    (
        "THREAD_CAPABILITIES_UPDATED_EVENT",
        THREAD_CAPABILITIES_UPDATED_EVENT,
        "thread.capabilities_updated",
    ),
    (
        "THREAD_CONVERSATION_EVENT",
        THREAD_CONVERSATION_EVENT,
        "thread.conversation_opened",
    ),
    (
        "THREAD_CREATED_EVENT",
        THREAD_CREATED_EVENT,
        "thread.created",
    ),
    (
        "THREAD_DELETED_EVENT",
        THREAD_DELETED_EVENT,
        "thread.deleted",
    ),
    (
        "THREAD_PERMISSION_MODE_SET_EVENT",
        THREAD_PERMISSION_MODE_SET_EVENT,
        "thread.permission_mode_set",
    ),
    (
        "THREAD_REACTIVATED_EVENT",
        THREAD_REACTIVATED_EVENT,
        "thread.reactivated",
    ),
    (
        "THREAD_RENAMED_EVENT",
        THREAD_RENAMED_EVENT,
        "thread.renamed",
    ),
    (
        "THREAD_RETIRED_EVENT",
        THREAD_RETIRED_EVENT,
        "thread.retired",
    ),
    (
        "THREAD_VISITED_EVENT",
        THREAD_VISITED_EVENT,
        "thread.visited",
    ),
];

const STORED_ROW_KINDS: [(&str, &str, &str); 15] = [
    (
        "ACTIVITY_ITEM_RECORD_KIND",
        ACTIVITY_ITEM_RECORD_KIND,
        "activity_item",
    ),
    (
        "APPROVAL_REQUEST_RECORD_KIND",
        APPROVAL_REQUEST_RECORD_KIND,
        "approval_request",
    ),
    ("ATTEMPT_RECORD_KIND", ATTEMPT_RECORD_KIND, "attempt"),
    ("BINDING_RULE_KIND", BINDING_RULE_KIND, "binding_rule"),
    (
        "ENVIRONMENT_SETTING_KIND",
        ENVIRONMENT_SETTING_KIND,
        "environment_setting",
    ),
    (
        "LOCAL_AGENT_SETTINGS_KIND",
        LOCAL_AGENT_SETTINGS_KIND,
        "local_agent_settings",
    ),
    (
        "PENDING_REQUEST_MARK_RECORD_KIND",
        PENDING_REQUEST_MARK_RECORD_KIND,
        "pending_request_mark",
    ),
    ("PROJECT_RECORD_KIND", PROJECT_RECORD_KIND, "project"),
    (
        "PROVIDER_RECORD_KIND",
        PROVIDER_RECORD_KIND,
        "provider_record",
    ),
    ("RUN_RECORD_KIND", RUN_RECORD_KIND, "run"),
    ("STARTUP_REPORT_KIND", STARTUP_REPORT_KIND, "startup_report"),
    (
        "THREAD_CAPABILITIES_RECORD_KIND",
        THREAD_CAPABILITIES_RECORD_KIND,
        "thread_capabilities",
    ),
    (
        "THREAD_CATALOG_RECORD_KIND",
        THREAD_CATALOG_RECORD_KIND,
        "thread_catalog",
    ),
    (
        "THREAD_CONVERSATION_RECORD_KIND",
        THREAD_CONVERSATION_RECORD_KIND,
        "thread_conversation",
    ),
    ("THREAD_RECORD_KIND", THREAD_RECORD_KIND, "thread"),
];

fn probe_event(event_type: &str) -> Event {
    Event {
        event_sequence: 0,
        event_id: "evt-guard".to_string(),
        command_id: None,
        stream: "environment:guard".to_string(),
        stream_position: 1,
        event_type: event_type.to_string(),
        occurred_at: "2026-12-25T10:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(Vec::new()),
    }
}

fn scan_source_constants(suffix: &str) -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(SRC_DIR_NAME);
    let mut found = BTreeSet::new();
    collect_constants_in_dir(&root, suffix, &mut found);
    found
}

fn collect_constants_in_dir(dir: &Path, suffix: &str, found: &mut BTreeSet<String>) {
    let entries = fs::read_dir(dir).expect("read raktar-core src directory");
    for entry in entries {
        let path = entry.expect("src directory entry").path();
        if path.is_dir() {
            collect_constants_in_dir(&path, suffix, found);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some(RUST_EXTENSION) {
            collect_constants_in_file(&path, suffix, found);
        }
    }
}

fn collect_constants_in_file(path: &Path, suffix: &str, found: &mut BTreeSet<String>) {
    let text = fs::read_to_string(path).expect("read source file");
    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix(PUB_CONST_PREFIX) else {
            continue;
        };
        let Some((name, _)) = rest.split_once(STR_TYPE_MARKER) else {
            continue;
        };
        if name.ends_with(suffix) && !NON_ROW_KIND_CONSTANTS.contains(&name) {
            found.insert(name.to_string());
        }
    }
}

#[test]
fn stored_event_types_and_row_kinds_are_guarded_against_renames() {
    for (name, actual, expected) in STORED_EVENT_TYPES {
        assert_eq!(
            actual, expected,
            "stored event type {name} changed from {expected:?} to {actual:?}: {RENAME_GUARD_NOTICE}"
        );
        let result = apply(DecisionState::default(), &probe_event(expected));
        assert!(
            !matches!(result, Err(CoreError::UnknownEventType(_))),
            "stored event type {expected:?} ({name}) is no longer accepted by apply: {RENAME_GUARD_NOTICE}"
        );
    }

    for (name, actual, expected) in STORED_ROW_KINDS {
        assert_eq!(
            actual, expected,
            "stored row kind {name} changed from {expected:?} to {actual:?}: {RENAME_GUARD_NOTICE}"
        );
    }

    let expected_events: BTreeSet<String> = STORED_EVENT_TYPES
        .iter()
        .map(|(name, _, _)| (*name).to_string())
        .collect();
    assert_eq!(
        scan_source_constants(EVENT_CONST_SUFFIX),
        expected_events,
        "stored event type list in raktar-core changed: {RENAME_GUARD_NOTICE}"
    );

    let expected_kinds: BTreeSet<String> = STORED_ROW_KINDS
        .iter()
        .map(|(name, _, _)| (*name).to_string())
        .collect();
    assert_eq!(
        scan_source_constants(KIND_CONST_SUFFIX),
        expected_kinds,
        "stored row kind list in raktar-core changed: {RENAME_GUARD_NOTICE}"
    );
}
