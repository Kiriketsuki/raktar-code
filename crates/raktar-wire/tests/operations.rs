use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CHECK_REQUEST, COMMANDS_LABEL, CONNECTION_PASS, CREATE_THREAD,
    DELETE_THREAD, EDIT_QUEUED_MESSAGE, EMERGENCY_STOP, ENVIRONMENT_CARD_REQUEST,
    FILE_CONTENT_READ, FILE_DIFF_READ, HISTORY_PAGE, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE,
    LOCAL_AGENT_SETTINGS_UPDATE, MARK_THREAD_UNREAD, PROJECT_CREATE, PROVIDER_RECORD_READ,
    REMOVE_QUEUED_MESSAGE, RENAME_THREAD, REPOSITORY_STATE_READ, RETIRE_BLOCKED, RETIRE_THREAD,
    SEND_MESSAGE, SERVER_SETTINGS_READ, SERVER_SETTINGS_SAVE, SESSION_START,
    SET_THREAD_PERMISSION_MODE, SETTINGS_FILE_REJECTED, SOCKET_LABEL, STOP_THREAD, UNKNOWN_LABEL,
    VISIT_THREAD,
};

const OPERATIONS: [(&str, &str); 28] = [
    (ENVIRONMENT_CARD_REQUEST, "environment-card-request"),
    (SESSION_START, "session-start"),
    (CONNECTION_PASS, "connection-pass"),
    (CREATE_THREAD, "create-thread"),
    (SEND_MESSAGE, "send-message"),
    (STOP_THREAD, "stop-thread"),
    (SET_THREAD_PERMISSION_MODE, "set-thread-permission-mode"),
    (RETIRE_THREAD, "retire-thread"),
    (PROVIDER_RECORD_READ, "provider-record-read"),
    (CHECK_REQUEST, "check-request"),
    (LOCAL_AGENT_SETTINGS_UPDATE, "local-agent-settings-update"),
    (PROJECT_CREATE, "project-create"),
    (RENAME_THREAD, "rename-thread"),
    (DELETE_THREAD, "delete-thread"),
    (HISTORY_PAGE, "history-page"),
    (ANSWER_APPROVAL_REQUEST, "answer-approval-request"),
    (EMERGENCY_STOP, "emergency-stop"),
    (EDIT_QUEUED_MESSAGE, "edit-queued-message"),
    (REMOVE_QUEUED_MESSAGE, "remove-queued-message"),
    (VISIT_THREAD, "visit-thread"),
    (MARK_THREAD_UNREAD, "mark-thread-unread"),
    (SERVER_SETTINGS_READ, "server-settings-read"),
    (SERVER_SETTINGS_SAVE, "server-settings-save"),
    (KEYBOARD_BINDING_SAVE, "keyboard-binding-save"),
    (KEYBOARD_BINDING_RESET, "keyboard-binding-reset"),
    (FILE_CONTENT_READ, "file-content-read"),
    (REPOSITORY_STATE_READ, "repository-state-read"),
    (FILE_DIFF_READ, "file-diff-read"),
];

const ERROR_LABELS: [(&str, &str); 3] = [
    (COMMANDS_LABEL, "commands"),
    (UNKNOWN_LABEL, "unknown"),
    (SOCKET_LABEL, "socket"),
];

#[test]
fn operation_names_are_lower_case_kebab_case_without_last_word_command() {
    for (actual, expected) in OPERATIONS {
        assert_eq!(actual, expected);
        assert!(
            is_lower_kebab_case(actual),
            "operation {actual} is not lower-case kebab-case"
        );
        assert_ne!(
            actual.rsplit('-').next(),
            Some("command"),
            "operation {actual} ends with the word command"
        );
    }
}

#[test]
fn error_labels_match_the_spec() {
    for (actual, expected) in ERROR_LABELS {
        assert_eq!(actual, expected);
    }
}

#[test]
fn settings_file_rejected_reason_matches_spec() {
    assert_eq!(SETTINGS_FILE_REJECTED, "settings-file-rejected");
}

#[test]
fn retire_blocked_reason_matches_owner_rule() {
    assert_eq!(RETIRE_BLOCKED, "retire-blocked");
}

fn is_lower_kebab_case(value: &str) -> bool {
    fn valid_segment(segment: &str) -> bool {
        !segment.is_empty()
            && segment
                .chars()
                .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
    }
    let mut segments = value.split('-');
    let Some(first) = segments.next() else {
        return false;
    };
    valid_segment(first) && segments.all(valid_segment)
}
