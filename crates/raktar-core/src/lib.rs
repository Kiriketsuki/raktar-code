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

//! # Core decision logic
//!
//! This crate holds pure functions for the environment commands.
//! Time and identifiers enter as command inputs.
//! Every failure is a value.
//! The crate depends only on `raktar-messages`.

mod action_queue;
mod approval;
pub mod binding_rules;
mod emergency_stop;
mod local_agent_settings;
mod model_list;
mod permission;
mod project;
mod provider;
mod provider_settings_codec;
mod run_actions;
mod run_activity;
mod run_commands;
mod run_create;
mod run_inputs;
mod run_queue;
mod run_read_models;
mod run_recovery;
mod run_state;
mod run_steer;
mod run_turn_start;
mod run_types;
mod server_settings;
mod settings_file;
mod startup_report;
pub mod text;
mod text_scanner;
mod thread;
mod thread_capabilities;
mod thread_catalog;
mod thread_conversation;
mod thread_visits;
mod visit_time;

use binding_rules::{
    BINDING_RULE_RESET_EVENT, BINDING_RULE_SAVED_EVENT, BindingCommand, BindingProblem,
    BindingReply, BindingRule, BindingRuleError, BindingState, ResetBindingRule, SaveBindingRule,
};
use std::collections::BTreeMap;

pub use action_queue::{
    ActionQueue, ActionQueueError, MAX_ACTION_ATTEMPTS, PROCESS_ENDED_REASON, QueueKinds,
    QueuedAction, RETRY_BASE_DELAY_MS, RETRY_MAX_DELAY_MS, STEER_ACTION_KIND, STOP_ACTION_KIND,
    cancel_action, claim, enqueue, fail_unknown_kind, next_eligible_action, record_failure,
    record_success, retry_delay_ms, startup_recovery,
};
pub use approval::{
    AnswerApprovalRequest, ApprovalRequestEndReason, ApprovalRequestEnded, ApprovalRequestPending,
    approval_request_row_id, decide_answer_approval_request, decide_approval_request_ended,
    decide_approval_request_pending, record_request_row,
};
pub use emergency_stop::{EmergencyStop, decide_emergency_stop};
pub use local_agent_settings::{
    ENVIRONMENT_NAME_MAX_CHARS, LOCAL_AGENT_DISPLAY_NAME_MIN_CHARS, LOCAL_AGENT_SETTINGS_KIND,
    LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID, LocalAgentSettingsDecision,
    PROVIDER_ID_MAX_CHARS, SaveLocalAgentSettings, ValueRecordChange, is_valid_environment_name,
    is_valid_provider_id, local_agent_worker_settings_changed, normalize_environment_name,
    normalize_local_agent_settings,
};
pub use model_list::{
    AgentModel, AgentModelOptions, AgentModels, DEFAULT_MODEL_ID, MODEL_ID_MAX_CHARS,
    MODEL_LIST_MAX_ENTRIES, MODEL_NAME_MAX_CHARS, build_model_list, client_model_choice,
    default_model_entry,
};
pub use permission::{
    ApprovalOutcome, ChangedPaths, MAX_CHANGED_PATHS, RequestKind, ToolKind, approval_outcome,
    path_has_git_part, request_kind, workspace_change_allowed,
};
pub use project::{
    CreateProject, PROJECT_CREATED_EVENT, PROJECT_RECORD_KIND, PROJECT_TITLE_MAX_CHARS,
    ProjectError, WORKSPACE_ROOT_MAX_CHARS, project_title_within_limit, read_project_record,
    workspace_root_within_limit, workspace_roots_equal,
};
pub use provider::{
    CHECK_CACHE_FEW_MODELS_BASE_MS, CHECK_CACHE_FEW_MODELS_MAX_MS, CHECK_CACHE_MANY_MODELS_MS,
    LOCAL_AGENT_PERMISSION_MODES, NO_CHECK_CACHE_MS, PROVIDER_CHECK_FAILED_MESSAGE,
    PROVIDER_DISABLED_MESSAGE, PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_NOT_FOUND_MESSAGE,
    PROVIDER_RECORD_KIND, PROVIDER_RECORD_SAVED_EVENT, PROVIDER_SIGN_IN_REQUIRED_MESSAGE,
    PROVIDER_TIMEOUT_MESSAGE, ProviderCheckResult, ProviderDecision, RecordProviderCheck,
    check_cache_lifetime_ms, decode_stored_provider_record, record_provider_check,
};
pub use provider_settings_codec::{
    ACP_DRIVER_NAME, LOCAL_AGENT_ACCENT_COLOR_MIN_CHARS, PROVIDER_DRIVER_MAX_CHARS,
    PROVIDER_DRIVER_MIN_CHARS, StoredProviderSettings, decode_local_agent_settings,
    decode_stored_provider_settings, encode_local_agent_settings_record, is_valid_provider_driver,
    normalize_accent_color, normalize_provider_driver,
};
pub use raktar_messages::{ProjectRecord, StartupReportRecord, ThreadRecord};
pub use run_actions::turn_steer_action_id;
pub use run_activity::{ActivityItemUpdate, decide_activity_item_changed, stored_activity_item_id};
pub use run_commands::{SendMessage, StopThread, decide_send_message, decide_stop_thread};
pub use run_create::{CreateThreadWithFirstMessage, decide_create_thread_with_first_message};
pub use run_inputs::{
    TurnEnded, TurnStartFailed, TurnStarted, WorkspaceReady, decide_turn_ended,
    decide_turn_start_failed, decide_turn_started, decide_workspace_ready,
};
pub use run_queue::{
    EditQueuedMessage, RemoveQueuedMessage, decide_edit_queued_message,
    decide_remove_queued_message,
};
pub use run_read_models::{
    read_activity_item_record, read_approval_request_record, read_attempt_record,
    read_pending_request_mark, read_run_record, read_thread_catalog_summary,
};
pub use run_recovery::{
    StartupRecovery, decide_startup_recovery, is_open_item_status, queued_message_from_item,
    recovery_notice_item_id,
};
pub use run_state::{is_in_flight_status, presented_run, retire_blocker, thread_status_from_runs};
pub use run_turn_start::{
    StartTurnIds, SteerActionMode, SteerTurnIds, decode_start_turn_ids, decode_steer_turn_ids,
    turn_start_request, turn_steer_restart_request,
};
pub use run_types::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_STATUS_FAILED, ACTIVITY_ITEM_STATUS_INTERRUPTED, ACTIVITY_ITEM_STATUS_PENDING,
    ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_STATUS_WAITING,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE,
    ACTIVITY_ITEM_TYPE_NOTICE, ACTIVITY_ITEM_TYPE_REASONING, ANSWER_REQUEST_ACTION_KIND,
    APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT, APPROVAL_REQUEST_RECORD_KIND,
    ATTEMPT_CREATED_EVENT, ATTEMPT_REASON_INITIAL, ATTEMPT_REASON_STEER_RESTART,
    ATTEMPT_RECORD_KIND, ATTEMPT_STATUS_CANCELLED, ATTEMPT_STATUS_COMPLETED, ATTEMPT_STATUS_FAILED,
    ATTEMPT_STATUS_INTERRUPTED, ATTEMPT_STATUS_PENDING, ATTEMPT_STATUS_RUNNING,
    ATTEMPT_STATUS_SUPERSEDED, ATTEMPT_UPDATED_EVENT, DeliveryChoice, EMERGENCY_STOP_ACTION_KIND,
    EmergencyStopOutcome, FIRST_ATTEMPT_ORDINAL, FIRST_ITEM_NUMBER, FIRST_RUN_ORDINAL,
    MESSAGE_MAKER_AGENT, MESSAGE_MAKER_USER, MESSAGE_ROLE_ASSISTANT, MESSAGE_ROLE_USER,
    MESSAGE_TEXT_MAX_UTF16, NOTICE_MARK_WARNING, PENDING_REQUEST_MARK_RECORD_KIND,
    RELEASE_WORKER_ACTION_KIND, RESTART_NOTICE_TEXT, RUN_CREATED_EVENT, RUN_ORDINAL_STRIDE,
    RUN_RECORD_KIND, RUN_UPDATED_EVENT, RetireBlocker, RunDecision, RunError, RunReply,
    START_TURN_ACTION_KIND, THREAD_CATALOG_RECORD_KIND, THREAD_REACTIVATED_EVENT,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, THREAD_STATUS_IDLE,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_PREPARING, THREAD_STATUS_QUEUED,
    THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING, TurnEndState,
};
pub use server_settings::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, DISPLAY_NAME_SET_EVENT, ENVIRONMENT_SETTING_KIND,
    LEGACY_DISPLAY_NAME_SET_EVENT, SaveServerSettings,
};
pub use settings_file::{
    ResetServerSettings, SETTING_EVENT_PREFIX, SETTINGS_FILE_RESET_EVENT, SettingsFileRejected,
    reject_settings_file, replay_setting_event, reset_settings_file, settings_file_guard,
};
pub use startup_report::{
    RecordStartupReport, STARTUP_REPORT_CHANGED_EVENT, STARTUP_REPORT_KEY, STARTUP_REPORT_KIND,
    StartupReportDecision, read_startup_report_record, record_startup_report,
};
pub use text::{
    ID_MAX_LENGTH, TEXT_QUIET_RELEASE_MS, TEXT_STEP_INTERVAL_MS, TextStream, TextStreamStep,
    cut_utf16, id_within_limit, text_step, text_stream_end, text_stream_push, text_stream_quiet,
    text_stream_replace, trim_white_space, utf16_length,
};
pub use thread::{
    ACTIVITY_ITEM_CHANGED_EVENT, CreateThread, DEFAULT_THREAD_PAGE_SIZE, DeleteThread,
    PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_ROUTINE_ACTIONS,
    PERMISSION_MODE_UNRESTRICTED, PERMISSION_MODES, RenameThread, RetireThread,
    SetThreadPermissionMode, THREAD_CONVERSATION_EVENT, THREAD_CONVERSATION_RECORD_KIND,
    THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_EVENT_TYPES, THREAD_ID_NAMESPACE,
    THREAD_MODEL_MAX_CHARS, THREAD_PERMISSION_MODE_SET_EVENT, THREAD_RECORD_KIND,
    THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, THREAD_STREAM_PREFIX, THREAD_TITLE_MAX_CHARS,
    THREAD_VISITED_EVENT, ThreadError, WORK_STYLE_NORMAL, WORK_STYLE_PLAN_ONLY, WORK_STYLES,
    read_thread_record, thread_stream,
};
pub use thread_capabilities::{
    RecordThreadCapabilities, THREAD_CAPABILITIES_RECORD_KIND, THREAD_CAPABILITIES_UPDATED_EVENT,
    decide_record_thread_capabilities, read_thread_capabilities_record,
};
pub use thread_catalog::{thread_catalog_changes, thread_catalog_summary};
pub use thread_conversation::{
    CONVERSATION_LOST_NOTICE_TEXT, RecordThreadConversation, ThreadConversationDecision,
    decide_record_thread_conversation,
};
pub use thread_visits::{
    MarkThreadUnread, VisitThread, decide_mark_thread_unread, decide_visit_thread,
};

use raktar_messages::{
    ActionRequest, AttemptRecord, CapabilityReport, Event, LocalAgentSettings, MessageError,
    ProviderRecord, ReadModelChange, RunRecord, from_text,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    DisplayNameTooLong { units: usize, limit: usize },
    SettingsFileRejected(SettingsFileRejected),
    SettingsFileNotRejected,
    UnreadableProviderRecord,
    InvalidLocalAgentSettings,
    InvalidProviderId,
    BindingRule(BindingRuleError),
    Project(ProjectError),
    Thread(ThreadError),
    StreamPositionOverflow,
    UnknownEventType(String),
    Message(MessageError),
    Run(RunError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SaveServerSettings(SaveServerSettings),
    ResetServerSettings(ResetServerSettings),
    SaveBindingRule(SaveBindingRule),
    ResetBindingRule(ResetBindingRule),
    CreateProject(CreateProject),
    CreateThread(CreateThread),
    RenameThread(RenameThread),
    SetThreadPermissionMode(SetThreadPermissionMode),
    DeleteThread(DeleteThread),
    RetireThread(RetireThread),
    VisitThread(VisitThread),
    MarkThreadUnread(MarkThreadUnread),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub queued_actions: Vec<ActionRequest>,
    pub cancelled_action_ids: Vec<String>,
    pub reply: Reply,
    pub dropped_rule_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    ServerSettingsSaved {
        display_name: String,
    },
    BindingRuleSaved {
        effective: Vec<BindingRule>,
        problems: Vec<BindingProblem>,
    },
    BindingRuleReset {
        effective: Vec<BindingRule>,
        problems: Vec<BindingProblem>,
    },
    ProjectCreated {
        project: ProjectRecord,
    },
    ThreadCreated {
        thread: ThreadRecord,
    },
    ThreadRenamed,
    ThreadPermissionModeSet,
    ThreadDeleted,
    ThreadRetired,
    ThreadVisited,
    ThreadMarkedUnread,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecisionState {
    display_name: Option<String>,
    binding_rules: BindingState,
    environment_stream_position: u64,
    provider_records: Vec<(String, ProviderRecord)>,
    local_agent_settings: Vec<(String, LocalAgentSettings)>,
    projects: Vec<ProjectRecord>,
    threads: BTreeMap<String, ThreadRecord>,
    thread_stream_positions: BTreeMap<String, u64>,
    thread_capabilities: BTreeMap<String, CapabilityReport>,
    runs: BTreeMap<String, RunRecord>,
    attempts: BTreeMap<String, AttemptRecord>,
    item_numbers: BTreeMap<String, u64>,
    approval_requests: BTreeMap<String, approval::ApprovalRequestState>,
    thread_revived_at: BTreeMap<String, String>,
    settings_file_rejected: bool,
}

impl DecisionState {
    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    pub fn saved_binding_rules(&self) -> &[BindingRule] {
        self.binding_rules.saved()
    }

    pub fn environment_stream_position(&self) -> u64 {
        self.environment_stream_position
    }

    pub fn provider_record(&self, provider_id: &str) -> Option<&ProviderRecord> {
        self.provider_records
            .iter()
            .find(|(stored_id, _)| stored_id.as_str() == provider_id)
            .map(|(_, record)| record)
    }

    pub fn local_agent_settings(&self, provider_id: &str) -> Option<&LocalAgentSettings> {
        self.local_agent_settings
            .iter()
            .find(|(stored_id, _)| stored_id.as_str() == provider_id)
            .map(|(_, settings)| settings)
    }

    pub fn projects(&self) -> &[ProjectRecord] {
        &self.projects
    }

    pub fn project(&self, project_id: &str) -> Option<&ProjectRecord> {
        self.projects
            .iter()
            .find(|project| project.project_id == project_id)
    }

    pub fn active_project_at_root(&self, workspace_root: &str) -> Option<&ProjectRecord> {
        self.projects.iter().find(|project| {
            project.deleted_at.is_none()
                && workspace_roots_equal(&project.workspace_root, workspace_root)
        })
    }

    /// Returns the threads in thread id order.
    pub fn threads(&self) -> impl Iterator<Item = &ThreadRecord> {
        self.threads.values()
    }

    pub fn thread(&self, thread_id: &str) -> Option<&ThreadRecord> {
        self.threads.get(thread_id)
    }

    pub fn thread_capability_report(&self, thread_id: &str) -> CapabilityReport {
        self.thread_capabilities
            .get(thread_id)
            .cloned()
            .unwrap_or_else(CapabilityReport::acp_base)
    }

    pub fn stored_thread_capability_report(&self, thread_id: &str) -> Option<&CapabilityReport> {
        self.thread_capabilities.get(thread_id)
    }

    pub fn settings_file_rejected(&self) -> bool {
        self.settings_file_rejected
    }

    pub(crate) fn revived_at(&self, thread_id: &str) -> Option<&str> {
        self.thread_revived_at.get(thread_id).map(String::as_str)
    }

    pub(crate) fn record_revived_at(mut self, thread_id: &str, occurred_at: &str) -> Self {
        self.thread_revived_at
            .insert(thread_id.to_string(), occurred_at.to_string());
        self
    }

    pub(crate) fn with_stream_position(mut self, stream_position: u64) -> Self {
        self.environment_stream_position = stream_position;
        self
    }

    pub(crate) fn replace_provider_record(
        mut self,
        provider_id: String,
        record: ProviderRecord,
        stream_position: u64,
    ) -> Self {
        let mut records = Vec::with_capacity(self.provider_records.len().saturating_add(1));
        let mut incoming = Some(record);
        for (stored_id, stored_record) in self.provider_records {
            if stored_id.as_str() == provider_id.as_str() {
                if let Some(next_record) = incoming.take() {
                    records.push((stored_id, next_record));
                }
            } else {
                records.push((stored_id, stored_record));
            }
        }
        if let Some(next_record) = incoming {
            records.push((provider_id, next_record));
        }
        records.sort_by(|left, right| left.0.cmp(&right.0));
        self.provider_records = records;
        self.environment_stream_position = stream_position;
        self
    }

    pub(crate) fn replace_local_agent_settings(
        &mut self,
        provider_id: String,
        settings: LocalAgentSettings,
        stream_position: u64,
    ) {
        if let Some((_, stored)) = self
            .local_agent_settings
            .iter_mut()
            .find(|(stored_id, _)| stored_id.as_str() == provider_id.as_str())
        {
            *stored = settings;
        } else {
            self.local_agent_settings.push((provider_id, settings));
        }
        self.local_agent_settings
            .sort_by(|left, right| left.0.cmp(&right.0));
        self.environment_stream_position = stream_position;
    }

    pub(crate) fn replace_project(mut self, record: ProjectRecord) -> Self {
        let project_id = record.project_id.clone();
        let mut projects = Vec::with_capacity(self.projects.len().saturating_add(1));
        let mut incoming = Some(record);
        for stored in self.projects {
            if stored.project_id == project_id {
                if let Some(next_record) = incoming.take() {
                    projects.push(next_record);
                }
            } else {
                projects.push(stored);
            }
        }
        if let Some(next_record) = incoming {
            projects.push(next_record);
        }
        self.projects = projects;
        self
    }

    pub(crate) fn replace_thread(mut self, record: ThreadRecord, stream_position: u64) -> Self {
        let thread_id = record.thread_id.clone();
        self.threads.insert(thread_id.clone(), record);
        self.thread_stream_positions
            .insert(thread_id, stream_position);
        self
    }

    pub(crate) fn next_thread_stream_position(&self, thread_id: &str) -> Result<u64, CoreError> {
        let current = self
            .thread_stream_positions
            .get(thread_id)
            .copied()
            .unwrap_or(0);
        current
            .checked_add(1)
            .ok_or(CoreError::StreamPositionOverflow)
    }
}

pub fn decide_save_local_agent_settings(
    state: &DecisionState,
    command: &SaveLocalAgentSettings,
) -> Result<LocalAgentSettingsDecision, CoreError> {
    local_agent_settings::decide_save_local_agent_settings(state, command)
}

pub fn decide(state: &DecisionState, command: &Command) -> Result<Decision, CoreError> {
    match command {
        Command::SaveServerSettings(command) => {
            server_settings::decide_save_server_settings(state, command)
        }
        Command::ResetServerSettings(command) => {
            settings_file::decide_reset_server_settings(state, command)
        }
        Command::SaveBindingRule(command) => {
            decide_binding_rule(state, &BindingCommand::Save(command.clone()))
        }
        Command::ResetBindingRule(command) => {
            decide_binding_rule(state, &BindingCommand::Reset(command.clone()))
        }
        Command::CreateProject(command) => project::decide_create_project(state, command),
        Command::CreateThread(command) => thread::decide_create_thread(state, command),
        Command::RenameThread(command) => thread::decide_rename_thread(state, command),
        Command::SetThreadPermissionMode(command) => {
            thread::decide_set_thread_permission_mode(state, command)
        }
        Command::VisitThread(command) => thread_visits::decide_visit_thread(state, command),
        Command::MarkThreadUnread(command) => {
            thread_visits::decide_mark_thread_unread(state, command)
        }
        Command::DeleteThread(command) => thread::decide_delete_thread(state, command),
        Command::RetireThread(command) => thread::decide_retire_thread(state, command),
    }
}

fn decide_binding_rule(
    state: &DecisionState,
    command: &BindingCommand,
) -> Result<Decision, CoreError> {
    let stream_position = state
        .environment_stream_position
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let decision = binding_rules::decide(&state.binding_rules, command, stream_position)
        .map_err(CoreError::BindingRule)?;
    let reply = match decision.reply {
        BindingReply::Saved {
            effective,
            problems,
        } => Reply::BindingRuleSaved {
            effective,
            problems,
        },
        BindingReply::Reset {
            effective,
            problems,
        } => Reply::BindingRuleReset {
            effective,
            problems,
        },
    };
    Ok(Decision {
        events: decision.events,
        read_model_changes: decision.read_model_changes,
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply,
        dropped_rule_count: decision.dropped_rule_count,
    })
}

pub fn apply(state: DecisionState, event: &Event) -> Result<DecisionState, CoreError> {
    match event.event_type.as_str() {
        DISPLAY_NAME_SET_EVENT | LEGACY_DISPLAY_NAME_SET_EVENT => {
            server_settings::apply_display_name_set(state, event)
        }
        SETTINGS_FILE_RESET_EVENT => Ok(settings_file::apply_settings_file_reset(state, event)),
        LOCAL_AGENT_SETTINGS_SAVED_EVENT => {
            local_agent_settings::apply_local_agent_settings_saved(state, event)
        }
        BINDING_RULE_SAVED_EVENT | BINDING_RULE_RESET_EVENT => {
            let mut next = state;
            next.binding_rules =
                binding_rules::apply(next.binding_rules, event).map_err(CoreError::BindingRule)?;
            next.environment_stream_position = event.stream_position;
            Ok(next)
        }
        PROVIDER_RECORD_SAVED_EVENT => provider::apply_provider_record_changed(state, event),
        STARTUP_REPORT_CHANGED_EVENT => startup_report::apply_startup_report_changed(state, event),
        PROJECT_CREATED_EVENT => project::apply_project_created(state, event),
        THREAD_CREATED_EVENT
        | THREAD_RENAMED_EVENT
        | THREAD_PERMISSION_MODE_SET_EVENT
        | THREAD_VISITED_EVENT
        | THREAD_RETIRED_EVENT
        | THREAD_DELETED_EVENT
        | THREAD_REACTIVATED_EVENT => thread::apply_thread_event(state, event),
        THREAD_CONVERSATION_EVENT => {
            thread_conversation::apply_thread_conversation_event(state, event)
        }
        THREAD_CAPABILITIES_UPDATED_EVENT => {
            thread_capabilities::apply_thread_capabilities_event(state, event)
        }
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT
        | RUN_CREATED_EVENT
        | RUN_UPDATED_EVENT
        | ATTEMPT_CREATED_EVENT
        | ATTEMPT_UPDATED_EVENT
        | APPROVAL_REQUEST_PENDING_EVENT
        | APPROVAL_REQUEST_ENDED_EVENT => run_state::apply_run_event(state, event),
        _ => Err(CoreError::UnknownEventType(event.event_type.clone())),
    }
}

pub fn rebuild(event_texts: &[String]) -> Result<DecisionState, CoreError> {
    rebuild_with_item_places_and_stream_positions(event_texts, &[], &[])
}

/// Rebuild state from event text, item places and stream positions of left-out events.
pub fn rebuild_with_item_places_and_stream_positions(
    event_texts: &[String],
    item_places: &[(String, u64)],
    excluded_stream_positions: &[(String, u64)],
) -> Result<DecisionState, CoreError> {
    let mut events = Vec::with_capacity(event_texts.len());
    for text in event_texts {
        events.push(from_text(text).map_err(CoreError::Message)?);
    }
    let last_settings = last_setting_event_indexes(&events);
    let last_reset = settings_file::last_reset_event_index(&events);
    let mut state = DecisionState::default();
    for (index, event) in events.iter().enumerate() {
        // Spec 15 B180: settings events before the last reset event do not count.
        if settings_file::is_before_last_reset(index, last_reset, &event.event_type) {
            continue;
        }
        // Spec 15 B171 to B174: setting events use the replay hook.
        // Spec 03 E12: every other unknown event type keeps the stop.
        if settings_file::is_setting_event_type(&event.event_type) {
            let key = setting_event_key(event, index);
            let is_last = last_settings.get(&key) == Some(&index);
            let Some(next) = replay_setting_event(state, event, is_last) else {
                return Err(CoreError::UnknownEventType(event.event_type.clone()));
            };
            state = next;
        } else {
            state = apply(state, event)?;
        }
    }
    let mut seeded = state;
    let run_by_ordinal: std::collections::HashMap<(String, u64), String> = seeded
        .runs
        .values()
        .map(|run| ((run.thread_id.clone(), run.ordinal), run.run_id.clone()))
        .collect();
    for (thread_id, place) in item_places {
        let run_ordinal = place
            .checked_div(RUN_ORDINAL_STRIDE)
            .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
        let Some(run_id) = run_by_ordinal.get(&(thread_id.clone(), run_ordinal)) else {
            continue;
        };
        run_state::record_item_place(&mut seeded, run_id, *place)?;
    }
    for (stream, stream_position) in excluded_stream_positions {
        run_state::seed_thread_stream_position(&mut seeded, stream, *stream_position)?;
    }
    Ok(seeded)
}

// Spec 15 B174: only the last event of each setting holds its stored value.
// For provider records and local agent settings one provider is one setting.
fn last_setting_event_indexes(events: &[Event]) -> std::collections::HashMap<String, usize> {
    let mut last = std::collections::HashMap::new();
    for (index, event) in events.iter().enumerate() {
        if settings_file::is_known_setting_event_type(&event.event_type) {
            last.insert(setting_event_key(event, index), index);
        }
    }
    last
}

fn setting_event_key(event: &Event, index: usize) -> String {
    match event.event_type.as_str() {
        DISPLAY_NAME_SET_EVENT | LEGACY_DISPLAY_NAME_SET_EVENT => {
            DISPLAY_NAME_SET_EVENT.to_string()
        }
        PROVIDER_RECORD_SAVED_EVENT | LOCAL_AGENT_SETTINGS_SAVED_EVENT => {
            provider_setting_key(event, index)
        }
        other => other.to_string(),
    }
}

fn provider_setting_key(event: &Event, index: usize) -> String {
    let provider_id = raktar_messages::record_field(&event.payload, "provider_id")
        .ok()
        .and_then(|value| match value {
            raktar_messages::Value::Text(text) => Some(text.as_str()),
            _ => None,
        });
    match provider_id {
        Some(provider_id) => format!("{}:{provider_id}", event.event_type),
        None => format!("{}:bad-{index}", event.event_type),
    }
}
