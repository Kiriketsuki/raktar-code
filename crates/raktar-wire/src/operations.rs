//! Wire operation names of the Slice 1 specifications.

/// Wire operation name for the environment card request in spec 01.
pub const ENVIRONMENT_CARD_REQUEST: &str = "environment-card-request";
/// Wire operation name for the session start message in spec 02.
pub const SESSION_START: &str = "session-start";
/// Wire operation name for the connection pass message in spec 02.
pub const CONNECTION_PASS: &str = "connection-pass";
/// Wire operation name for the create thread message in spec 04.
pub const CREATE_THREAD: &str = "create-thread";
/// Wire operation name for the send message message in spec 04.
pub const SEND_MESSAGE: &str = "send-message";
/// Wire operation name for the stop thread message in spec 04.
pub const STOP_THREAD: &str = "stop-thread";
/// Wire operation name for the retire thread message in spec 04.
pub const RETIRE_THREAD: &str = "retire-thread";
/// Wire operation name for the provider record read message in spec 06.
pub const PROVIDER_RECORD_READ: &str = "provider-record-read";
/// Wire operation name for the check request message in spec 06.
pub const CHECK_REQUEST: &str = "check-request";
/// Wire operation name for the local agent settings update message in spec 06.
pub const LOCAL_AGENT_SETTINGS_UPDATE: &str = "local-agent-settings-update";
/// Wire operation name for the project create command in spec 07.
pub const PROJECT_CREATE: &str = "project-create";
/// Wire operation name for the rename thread command in spec 09.
pub const RENAME_THREAD: &str = "rename-thread";
/// Wire operation name for the delete thread command in spec 09.
pub const DELETE_THREAD: &str = "delete-thread";
/// Wire operation name for the history page call in spec 11 and spec 02.
pub const HISTORY_PAGE: &str = "history-page";
/// Wire operation name for the answer approval request message in spec 12.
pub const ANSWER_APPROVAL_REQUEST: &str = "answer-approval-request";
/// Wire operation name for the emergency stop command in spec 13.
pub const EMERGENCY_STOP: &str = "emergency-stop";
/// Wire operation name for the edit queued message command in spec 13.
pub const EDIT_QUEUED_MESSAGE: &str = "edit-queued-message";
/// Wire operation name for the remove queued message command in spec 13.
pub const REMOVE_QUEUED_MESSAGE: &str = "remove-queued-message";
/// Wire operation name for the visit thread command in spec 13.
pub const VISIT_THREAD: &str = "visit-thread";
/// Wire operation name for the mark thread unread command in spec 13.
pub const MARK_THREAD_UNREAD: &str = "mark-thread-unread";
/// Wire operation name for the server settings read message in spec 15.
pub const SERVER_SETTINGS_READ: &str = "server-settings-read";
/// Wire operation name for the server settings save message in spec 15.
pub const SERVER_SETTINGS_SAVE: &str = "server-settings-save";
/// Wire operation name for the server settings reset message in spec 15.
pub const SERVER_SETTINGS_RESET: &str = "server-settings-reset";
/// Wire operation name for the keyboard binding save message in spec 15.
pub const KEYBOARD_BINDING_SAVE: &str = "keyboard-binding-save";
/// Wire operation name for the keyboard binding reset message in spec 15.
pub const KEYBOARD_BINDING_RESET: &str = "keyboard-binding-reset";
/// Payload field name for the display name in server settings save in spec 15.
pub const PAYLOAD_FIELD_DISPLAY_NAME: &str = "display_name";
/// Payload field name for the new binding in keyboard binding save in spec 15.
pub const PAYLOAD_FIELD_BINDING: &str = "binding";
/// Payload field name for the replaced binding in keyboard binding messages in spec 15.
pub const PAYLOAD_FIELD_REPLACED_BINDING: &str = "replaced_binding";
/// Payload field name for the default binding in keyboard binding reset in spec 15.
pub const PAYLOAD_FIELD_DEFAULT_BINDING: &str = "default_binding";
/// Payload field name for the action of a keyboard binding rule in spec 15.
pub const PAYLOAD_FIELD_ACTION: &str = "action";
/// Payload field name for the approval decision in the answer approval request message.
pub const PAYLOAD_FIELD_APPROVAL_DECISION: &str = "approval_decision";
/// Payload field name for the chord of a keyboard binding rule in spec 15.
pub const PAYLOAD_FIELD_CHORD: &str = "chord";
/// Payload field name for the optional condition of a keyboard binding rule in spec 15.
pub const PAYLOAD_FIELD_CONDITION: &str = "condition";
/// Reason and problem kind for a rejected settings file in spec 15.
pub const SETTINGS_FILE_REJECTED: &str = "settings-file-rejected";
/// Reason for a reset while the server holds no rejected settings file in spec 15.
pub const SETTINGS_FILE_NOT_REJECTED: &str = "settings-file-not-rejected";
/// Wire operation name for the file content read message in spec 16.
pub const FILE_CONTENT_READ: &str = "file-content-read";
/// Wire operation name for the repository state read message in spec 19.
pub const REPOSITORY_STATE_READ: &str = "repository-state-read";
/// Wire operation name for the file diff read message in spec 19 and spec 16.
pub const FILE_DIFF_READ: &str = "file-diff-read";
/// Error label for the command route before the server reads the operation name in spec 02.
pub const COMMANDS_LABEL: &str = "commands";
/// Error label for an unknown route in spec 02.
pub const UNKNOWN_LABEL: &str = "unknown";
/// Error label for a socket frame error in spec 02.
pub const SOCKET_LABEL: &str = "socket";
