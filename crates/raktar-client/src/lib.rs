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

//! Client side of the Raktar Code wire protocol.

mod catalog_view;
mod commands;
mod connection;
mod error;
mod failure;
mod file_content;
mod file_diff;
mod history_page;
mod http;
pub mod identity_client;
mod queued_messages;
mod read_call;
mod settings;
mod socket;
mod streams;
mod supervisor;
mod thread_actions;
mod thread_events;
mod thread_view;
mod typed_commands;

pub use catalog_view::{
    CATALOG_CLOSE_DELAY, CatalogAction, CatalogEvent, CatalogPhase, CatalogView, ProfileStamp,
    SNAPSHOT_RESUME_MAX_AGE, SnapshotStamp,
};
pub use commands::{SEND_MESSAGE_RETRY_LIMIT, SEND_MESSAGE_TIME_LIMIT};
pub use connection::{
    ATTEMPT_TIME_LIMIT, AttemptTiming, ConnectionClient, ConnectionConfig, FIRST_LIVE_TIME_LIMIT,
    SESSION_START_RETRY_DELAY, StartupTokenSource,
};
pub use error::{ClientError, ClientErrorKind, CommandRefusal};
pub use failure::FailureReason;
pub use file_content::FileContentResult;
pub use file_diff::{FileChange, FileChangeKind, FileDiffResult};
pub use http::{ENVIRONMENT_CARD_TIME_LIMIT, HttpClient};
pub use identity_client::IdentityClient;
pub use queued_messages::{
    EditQueuedMessageInput, EditQueuedMessageReply, RemoveQueuedMessageInput,
    RemoveQueuedMessageReply,
};
pub use raktar_wire::HistoryPageReply;
pub use settings::{
    BindingProblem, BindingReply, BindingRule, ServerSettingsResetReply, ServerSettingsView,
    SettingsFileProblem,
};
pub use socket::{CatchUp, Socket, SocketMessage};
pub use streams::{CatalogStreamEvent, EnvironmentStreamEvent, Subscription, ThreadStreamEvent};
pub use supervisor::{
    AFTER_LIVE_DROP_MAX, AFTER_LIVE_DROP_MIN, ConnectionState, ConnectionUpdate, FIRST_FAILURE_MAX,
    FIRST_FAILURE_MIN, IDLE_CLOSE, KeepAliveTiming, LIVE_DROP_MAX, LIVE_DROP_MIN, MAX_RETRY_DELAY,
    PING_AFTER_SILENCE, PING_CLOSE_GUARD, STABLE_CONNECTION, Supervisor, SupervisorEffect,
};
pub use thread_actions::{
    DeleteThreadInput, DeleteThreadReply, RenameThreadInput, RenameThreadReply,
};
pub use thread_view::{
    NOTE_DELAY, NOTE_STAY, THREAD_KEEP_DELAY, THREAD_TEXT_LIMIT, ThreadAction, ThreadEvent,
    ThreadEventClassifier, ThreadNote, ThreadPhase, ThreadView, default_event_classifier,
};
pub use typed_commands::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, ApprovalDecision, CheckRequestInput,
    CheckRequestReply, CreateProjectInput, CreateProjectReply, CreateThreadInput,
    CreateThreadMessage, CreateThreadReply, EmergencyStopInput, EmergencyStopOutcome,
    EmergencyStopReply, LocalAgentSettingsReply, LocalAgentSettingsUpdate, LocalAgentSettingsView,
    LocalAgentVariable, LocalAgentVariableView, MarkThreadUnreadInput, MarkThreadUnreadReply,
    MessageDelivery, PermissionMode, ProjectRecord, ProviderModel, ProviderRecord, ProviderStatus,
    SendMessageInput, SendMessageReply, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
    SignInStatus, StopThreadInput, StopThreadReply, VisitThreadInput, VisitThreadReply, WorkStyle,
};
