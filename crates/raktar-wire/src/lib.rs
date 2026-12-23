#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )
)]

//! Wire contract for Raktar Code clients and server.
//!
//! This crate holds the envelope, frame limits, version rule, error tags and
//! the session, pass and stream records of the wire protocol.
//! It defines no domain event type.

mod envelope;
mod error;
mod events;
mod frame;
mod limits;
mod operations;
mod secrets;
mod session;
mod snapshot_split;
mod stream;
mod timestamp;

pub use envelope::{Envelope, EnvelopeKind, VERSION_PATH_PREFIX, WIRE_VERSION};
pub use error::{ErrorPayload, ErrorTag, WireFailure};
pub use events::{
    ACTIVITY_ITEM_CHANGED_EVENT, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    ATTEMPT_CREATED_EVENT, ATTEMPT_UPDATED_EVENT, CATALOG_CHANGE_PROJECT_CHANGED,
    CATALOG_CHANGE_PROJECT_REMOVED, CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED,
    CATALOG_ROW_ID_FIELD, RUN_CREATED_EVENT, RUN_UPDATED_EVENT, THREAD_CREATED_EVENT,
    THREAD_DELETED_EVENT, THREAD_EVENT_TYPES, THREAD_REACTIVATED_EVENT, THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT,
};
pub use frame::{
    FrameKind, decode_frame, decode_http, decode_http_reply, decode_socket, encode_frame,
    encode_http, encode_http_reply, encode_socket,
};
pub use limits::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, MAX_HTTP_BODY_BYTES,
    MAX_SOCKET_FRAME_BYTES, MIN_SNAPSHOT_PARTS, THREAD_REPLAY_MAX_BYTES, THREAD_REPLAY_MAX_EVENTS,
};
pub use operations::{
    ANSWER_APPROVAL_REQUEST, CHECK_REQUEST, COMMANDS_LABEL, CONNECTION_PASS, CREATE_THREAD,
    DELETE_THREAD, EDIT_QUEUED_MESSAGE, EMERGENCY_STOP, ENVIRONMENT_CARD_REQUEST,
    FILE_CONTENT_READ, FILE_DIFF_READ, HISTORY_PAGE, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE,
    LOCAL_AGENT_SETTINGS_UPDATE, MARK_THREAD_UNREAD, PAYLOAD_FIELD_ACTION,
    PAYLOAD_FIELD_APPROVAL_DECISION, PAYLOAD_FIELD_BINDING, PAYLOAD_FIELD_CHORD,
    PAYLOAD_FIELD_CONDITION, PAYLOAD_FIELD_DEFAULT_BINDING, PAYLOAD_FIELD_DISPLAY_NAME,
    PAYLOAD_FIELD_REPLACED_BINDING, PROJECT_CREATE, PROVIDER_RECORD_READ, REMOVE_QUEUED_MESSAGE,
    RENAME_THREAD, REPOSITORY_STATE_READ, RETIRE_THREAD, SEND_MESSAGE, SERVER_SETTINGS_READ,
    SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE, SESSION_START, SETTINGS_FILE_NOT_REJECTED,
    SETTINGS_FILE_REJECTED, SOCKET_LABEL, STOP_THREAD, UNKNOWN_LABEL, VISIT_THREAD,
};
pub use secrets::{ConnectionPass, SessionToken, StartupToken};
pub use session::{PassReply, SessionStartReply, SessionStartRequest};
pub use snapshot_split::{
    SNAPSHOT_PART_FIELD, SNAPSHOT_SPLIT_CHUNK_BYTES, SnapshotJoin, SnapshotJoiner, SnapshotPart,
    SnapshotSplitter, snapshot_part_from_payload,
};
pub use stream::{
    CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate, ENVIRONMENT_STREAM,
    EnvironmentPart, EnvironmentSnapshot, EnvironmentUpdate, HistoryPageReply, Marker,
    SubscribeRequest, TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate,
};
pub use timestamp::{Timestamp, TimestampError};
