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
/// Wire operation name for the set thread permission mode command in spec 04.
pub const SET_THREAD_PERMISSION_MODE: &str = "set-thread-permission-mode";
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
/// Payload field name for a visit time in spec 13.
pub const PAYLOAD_FIELD_VISIT_TIME: &str = "visit_time";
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
/// Payload field name for a request id in spec 12.
pub const PAYLOAD_FIELD_REQUEST_ID: &str = "request_id";
/// Payload field name for the chord of a keyboard binding rule in spec 15.
pub const PAYLOAD_FIELD_CHORD: &str = "chord";
/// Payload field name for the optional condition of a keyboard binding rule in spec 15.
pub const PAYLOAD_FIELD_CONDITION: &str = "condition";
/// Payload field name for a project id in spec 07.
pub const PAYLOAD_FIELD_PROJECT_ID: &str = "project_id";
/// Payload field name for a workspace root in spec 07.
pub const PAYLOAD_FIELD_WORKSPACE_ROOT: &str = "workspace_root";
/// Payload field name for the create folder choice in spec 07.
pub const PAYLOAD_FIELD_CREATE_FOLDER: &str = "create_folder";
/// Payload field name for a thread id in spec 04.
pub const PAYLOAD_FIELD_THREAD_ID: &str = "thread_id";
/// Payload field name for a run id in spec 13.
pub const PAYLOAD_FIELD_RUN_ID: &str = "run_id";
/// Payload field name for a title in spec 04.
pub const PAYLOAD_FIELD_TITLE: &str = "title";
/// Payload field name for a configured provider id in spec 04 and spec 06.
pub const PAYLOAD_FIELD_PROVIDER_ID: &str = "provider_id";
/// Payload field name for a model in spec 04.
pub const PAYLOAD_FIELD_MODEL: &str = "model";
/// Payload field name for a permission mode in spec 04.
pub const PAYLOAD_FIELD_PERMISSION_MODE: &str = "permission_mode";
/// Payload field name for the emergency stop outcome in spec 13.
pub const PAYLOAD_FIELD_OUTCOME: &str = "outcome";
/// Payload field name for the shared thread ids of an emergency stop in spec 13.
pub const PAYLOAD_FIELD_SHARED_THREAD_IDS: &str = "shared_thread_ids";
/// Payload field name for a work style in spec 04.
pub const PAYLOAD_FIELD_WORK_STYLE: &str = "work_style";
/// Payload field name for a first message in spec 04.
pub const PAYLOAD_FIELD_FIRST_MESSAGE: &str = "first_message";
/// Payload field name for a message id in spec 04.
pub const PAYLOAD_FIELD_MESSAGE_ID: &str = "message_id";
/// Payload field name for a message text in spec 04.
pub const PAYLOAD_FIELD_TEXT: &str = "text";
/// Payload field name for a delivery choice in spec 04.
pub const PAYLOAD_FIELD_DELIVERY: &str = "delivery";
/// Delivery value for an automatic message in spec 04.
pub const DELIVERY_AUTOMATIC: &str = "automatic";
/// Delivery value for a queued message in spec 04.
pub const DELIVERY_QUEUE: &str = "queue";
/// Delivery value for a steer message in spec 04.
pub const DELIVERY_STEER: &str = "steer";
/// Payload field name for the enabled flag of the local agent in spec 06.
pub const PAYLOAD_FIELD_ENABLED: &str = "enabled";
/// Payload field name for the executable of the local agent in spec 06.
pub const PAYLOAD_FIELD_EXECUTABLE: &str = "executable";
/// Payload field name for the arguments of the local agent in spec 06.
pub const PAYLOAD_FIELD_ARGUMENTS: &str = "arguments";
/// Payload field name for the environment variables of the local agent in spec 06.
pub const PAYLOAD_FIELD_ENVIRONMENT_VARIABLES: &str = "environment_variables";
/// Payload field name for an environment variable name in spec 06.
pub const PAYLOAD_FIELD_NAME: &str = "name";
/// Payload field name for an environment variable value in spec 06.
pub const PAYLOAD_FIELD_VALUE: &str = "value";
/// Payload field name for an environment variable sensitive flag in spec 06.
pub const PAYLOAD_FIELD_SENSITIVE: &str = "sensitive";
/// Payload field name for an environment variable redacted flag in spec 06.
pub const PAYLOAD_FIELD_REDACTED: &str = "redacted";
/// Payload field name for a reply cursor in spec 02.
pub const PAYLOAD_FIELD_CURSOR: &str = "cursor";
/// Payload field name for a created project record in spec 07.
pub const PAYLOAD_FIELD_PROJECT: &str = "project";
/// Payload field name for a thread projection in spec 04.
pub const PAYLOAD_FIELD_PROJECTION: &str = "projection";
/// Payload field name for a repeat flag in spec 04.
pub const PAYLOAD_FIELD_REPEAT: &str = "repeat";
/// Payload field name for saved settings in spec 06 and spec 15.
pub const PAYLOAD_FIELD_SETTINGS: &str = "settings";
/// Payload field name for provider records in spec 06.
pub const PAYLOAD_FIELD_PROVIDER_RECORDS: &str = "provider_records";
/// Payload field name for the startup report in spec 07.
pub const PAYLOAD_FIELD_STARTUP_REPORT: &str = "startup_report";
/// Wire operation name for the startup report read message in spec 07 and spec 02.
pub const STARTUP_REPORT_READ: &str = "startup-report-read";
/// Payload detail field name for an error reason in spec 02.
pub const PAYLOAD_FIELD_REASON: &str = "reason";
/// Payload detail field name for a required scope in spec 02.
pub const PAYLOAD_FIELD_REQUIRED_SCOPE: &str = "required_scope";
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
