use super::{
    ApprovalCapabilities, CapabilityReport, CheckpointCapabilities, ContextCapabilities,
    ConversationCapabilities, EndStatusQuality, IdStrength, IdentityCapabilities,
    PlanningCapabilities, PolicyCapability, SessionCapabilities, StreamingCapabilities,
    SubagentCapabilities, ThreadCapabilitiesRecord, ToolCapabilities, TurnCapabilities,
};
use crate::messages::{required, wrong_kind};
use crate::value::{ErrorKind, FromValue, ToValue, Value, ValueError};

const END_STATUS_STRONG: &str = "strong";
const ID_STRENGTH_STRONG: &str = "strong";
const ID_STRENGTH_WEAK: &str = "weak";

const FIELD_SESSIONS: &str = "sessions";
const FIELD_CONVERSATIONS: &str = "conversations";
const FIELD_TURNS: &str = "turns";
const FIELD_STREAMING: &str = "streaming";
const FIELD_TOOLS: &str = "tools";
const FIELD_APPROVALS: &str = "approvals";
const FIELD_PLANNING: &str = "planning";
const FIELD_SUBAGENTS: &str = "subagents";
const FIELD_CONTEXT: &str = "context";
const FIELD_CHECKPOINTS: &str = "checkpoints";
const FIELD_IDENTITY: &str = "identity";
const FIELD_POLICY: &str = "policy";

const FIELD_THREAD_ID: &str = "thread_id";
const FIELD_CAPABILITY_REPORT: &str = "capability_report";

const FIELD_MANY_CONVERSATIONS_PER_WORKER: &str = "many_conversations_per_worker";
const FIELD_MODEL_SWITCH: &str = "model_switch";
const FIELD_PROVIDER_SWITCH_WITH_HANDOFF: &str = "provider_switch_with_handoff";
const FIELD_PERMISSION_MODE_SWITCH: &str = "permission_mode_switch";
const FIELD_PENDING_REQUESTS_ACROSS_RESTART: &str = "pending_requests_across_restart";

const FIELD_EMPTY_CONVERSATION: &str = "empty_conversation";
const FIELD_SNAPSHOT_READ: &str = "snapshot_read";
const FIELD_ROLLBACK_THROUGH_FRESH_SESSION: &str = "rollback_through_fresh_session";
const FIELD_FORK: &str = "fork";
const FIELD_FORK_FROM_TURN: &str = "fork_from_turn";
const FIELD_NATIVE_ID_EXPOSED: &str = "native_id_exposed";

const FIELD_NATIVE_TURN_ID: &str = "native_turn_id";
const FIELD_START_AND_END_EVENTS: &str = "start_and_end_events";
const FIELD_INTERRUPT: &str = "interrupt";
const FIELD_NATIVE_RESUME: &str = "native_resume";
const FIELD_ACTIVE_STEERING: &str = "active_steering";
const FIELD_STEER_BY_INTERRUPT_AND_RESTART: &str = "steer_by_interrupt_and_restart";
const FIELD_QUEUED_MESSAGES: &str = "queued_messages";
const FIELD_END_STATUS_QUALITY: &str = "end_status_quality";

const FIELD_ASSISTANT_TEXT: &str = "assistant_text";
const FIELD_REASONING: &str = "reasoning";
const FIELD_TOOL_OUTPUT: &str = "tool_output";
const FIELD_PLAN_TEXT: &str = "plan_text";
const FIELD_MESSAGE_COMPLETION: &str = "message_completion";

const FIELD_ITEM_IDS: &str = "item_ids";
const FIELD_START_COMPLETION_OUTPUT_EVENTS: &str = "start_completion_output_events";
const FIELD_MCP_TOOLS: &str = "mcp_tools";
const FIELD_DYNAMIC_CALLBACKS: &str = "dynamic_callbacks";

const FIELD_COMMAND: &str = "command";
const FIELD_FILE_READ: &str = "file_read";
const FIELD_FILE_CHANGE: &str = "file_change";
const FIELD_PATCH: &str = "patch";
const FIELD_NATIVE_REQUEST_IDS: &str = "native_request_ids";
const FIELD_LIVE_ONLY_CALLBACKS: &str = "live_only_callbacks";
const FIELD_SUBAGENT_ORIGIN: &str = "subagent_origin";

const FIELD_PLAN_UPDATES: &str = "plan_updates";
const FIELD_TODO_LIST: &str = "todo_list";
const FIELD_STRUCTURED_QUESTIONS: &str = "structured_questions";
const FIELD_PROPOSED_PLAN: &str = "proposed_plan";
const FIELD_PLAN_DELTA_ITEM_IDS: &str = "plan_delta_item_ids";

const FIELD_SPAWN: &str = "spawn";
const FIELD_NESTED: &str = "nested";
const FIELD_MESSAGE: &str = "message";
const FIELD_CANCEL: &str = "cancel";

const FIELD_SYSTEM_AND_DEVELOPER_CONTEXT: &str = "system_and_developer_context";
const FIELD_SYNTHETIC_USER_CONTEXT: &str = "synthetic_user_context";
const FIELD_SUMMARIES: &str = "summaries";
const FIELD_HANDOFF_SUMMARIES: &str = "handoff_summaries";
const FIELD_DELTA_THREAD_HANDOFF: &str = "delta_thread_handoff";
const FIELD_FULL_THREAD_HANDOFF: &str = "full_thread_handoff";

const FIELD_APP_FILESYSTEM_CHECKPOINT: &str = "app_filesystem_checkpoint";
const FIELD_NESTED_SCOPES: &str = "nested_scopes";
const FIELD_AGENT_CONVERSATION_ROLLBACK: &str = "agent_conversation_rollback";
const FIELD_AGENT_ROLLBACK_RETURNS_SNAPSHOT: &str = "agent_rollback_returns_snapshot";
const FIELD_AGENT_READS_SNAPSHOT: &str = "agent_reads_snapshot";

const FIELD_CONVERSATION_ID: &str = "conversation_id";
const FIELD_TURN_ID: &str = "turn_id";
const FIELD_ITEM_ID: &str = "item_id";
const FIELD_REQUEST_ID: &str = "request_id";

const FIELD_PERMISSION_POLICY_ENFORCED_AT_CLIENT_BOUNDARY: &str =
    "permission_policy_enforced_at_client_boundary";

fn push_field<T: ToValue>(fields: &mut Vec<(String, Value)>, name: &str, value: &T) {
    fields.push((name.to_string(), value.to_value()));
}

macro_rules! record_codec {
    ($ty:ty { $($field:ident : $key:expr),+ $(,)? }) => {
        impl ToValue for $ty {
            fn to_value(&self) -> Value {
                let mut fields = Vec::new();
                $(push_field(&mut fields, $key, &self.$field);)+
                Value::Record(fields)
            }
        }

        impl FromValue for $ty {
            fn from_value(value: Value) -> Result<Self, ValueError> {
                Ok(Self {
                    $($field: required(&value, $key)?,)+
                })
            }
        }
    };
}

record_codec!(CapabilityReport {
    sessions: FIELD_SESSIONS,
    conversations: FIELD_CONVERSATIONS,
    turns: FIELD_TURNS,
    streaming: FIELD_STREAMING,
    tools: FIELD_TOOLS,
    approvals: FIELD_APPROVALS,
    planning: FIELD_PLANNING,
    subagents: FIELD_SUBAGENTS,
    context: FIELD_CONTEXT,
    checkpoints: FIELD_CHECKPOINTS,
    identity: FIELD_IDENTITY,
    policy: FIELD_POLICY,
});

record_codec!(ThreadCapabilitiesRecord {
    thread_id: FIELD_THREAD_ID,
    capability_report: FIELD_CAPABILITY_REPORT,
});

record_codec!(SessionCapabilities {
    many_conversations_per_worker: FIELD_MANY_CONVERSATIONS_PER_WORKER,
    model_switch: FIELD_MODEL_SWITCH,
    provider_switch_with_handoff: FIELD_PROVIDER_SWITCH_WITH_HANDOFF,
    permission_mode_switch: FIELD_PERMISSION_MODE_SWITCH,
    pending_requests_across_restart: FIELD_PENDING_REQUESTS_ACROSS_RESTART,
});

record_codec!(ConversationCapabilities {
    empty_conversation: FIELD_EMPTY_CONVERSATION,
    snapshot_read: FIELD_SNAPSHOT_READ,
    rollback_through_fresh_session: FIELD_ROLLBACK_THROUGH_FRESH_SESSION,
    fork: FIELD_FORK,
    fork_from_turn: FIELD_FORK_FROM_TURN,
    native_id_exposed: FIELD_NATIVE_ID_EXPOSED,
});

record_codec!(TurnCapabilities {
    native_turn_id: FIELD_NATIVE_TURN_ID,
    start_and_end_events: FIELD_START_AND_END_EVENTS,
    interrupt: FIELD_INTERRUPT,
    native_resume: FIELD_NATIVE_RESUME,
    active_steering: FIELD_ACTIVE_STEERING,
    steer_by_interrupt_and_restart: FIELD_STEER_BY_INTERRUPT_AND_RESTART,
    queued_messages: FIELD_QUEUED_MESSAGES,
    end_status_quality: FIELD_END_STATUS_QUALITY,
});

record_codec!(StreamingCapabilities {
    assistant_text: FIELD_ASSISTANT_TEXT,
    reasoning: FIELD_REASONING,
    tool_output: FIELD_TOOL_OUTPUT,
    plan_text: FIELD_PLAN_TEXT,
    message_completion: FIELD_MESSAGE_COMPLETION,
});

record_codec!(ToolCapabilities {
    item_ids: FIELD_ITEM_IDS,
    start_completion_output_events: FIELD_START_COMPLETION_OUTPUT_EVENTS,
    mcp_tools: FIELD_MCP_TOOLS,
    dynamic_callbacks: FIELD_DYNAMIC_CALLBACKS,
});

record_codec!(ApprovalCapabilities {
    command: FIELD_COMMAND,
    file_read: FIELD_FILE_READ,
    file_change: FIELD_FILE_CHANGE,
    patch: FIELD_PATCH,
    native_request_ids: FIELD_NATIVE_REQUEST_IDS,
    live_only_callbacks: FIELD_LIVE_ONLY_CALLBACKS,
    subagent_origin: FIELD_SUBAGENT_ORIGIN,
});

record_codec!(PlanningCapabilities {
    plan_updates: FIELD_PLAN_UPDATES,
    todo_list: FIELD_TODO_LIST,
    structured_questions: FIELD_STRUCTURED_QUESTIONS,
    proposed_plan: FIELD_PROPOSED_PLAN,
    plan_delta_item_ids: FIELD_PLAN_DELTA_ITEM_IDS,
});

record_codec!(SubagentCapabilities {
    spawn: FIELD_SPAWN,
    nested: FIELD_NESTED,
    message: FIELD_MESSAGE,
    cancel: FIELD_CANCEL,
});

record_codec!(ContextCapabilities {
    system_and_developer_context: FIELD_SYSTEM_AND_DEVELOPER_CONTEXT,
    synthetic_user_context: FIELD_SYNTHETIC_USER_CONTEXT,
    summaries: FIELD_SUMMARIES,
    handoff_summaries: FIELD_HANDOFF_SUMMARIES,
    delta_thread_handoff: FIELD_DELTA_THREAD_HANDOFF,
    full_thread_handoff: FIELD_FULL_THREAD_HANDOFF,
});

record_codec!(CheckpointCapabilities {
    app_filesystem_checkpoint: FIELD_APP_FILESYSTEM_CHECKPOINT,
    nested_scopes: FIELD_NESTED_SCOPES,
    agent_conversation_rollback: FIELD_AGENT_CONVERSATION_ROLLBACK,
    agent_rollback_returns_snapshot: FIELD_AGENT_ROLLBACK_RETURNS_SNAPSHOT,
    agent_reads_snapshot: FIELD_AGENT_READS_SNAPSHOT,
});

record_codec!(IdentityCapabilities {
    conversation_id: FIELD_CONVERSATION_ID,
    turn_id: FIELD_TURN_ID,
    item_id: FIELD_ITEM_ID,
    request_id: FIELD_REQUEST_ID,
});

record_codec!(PolicyCapability {
    permission_policy_enforced_at_client_boundary:
        FIELD_PERMISSION_POLICY_ENFORCED_AT_CLIENT_BOUNDARY,
});

impl ToValue for EndStatusQuality {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Strong => END_STATUS_STRONG,
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for EndStatusQuality {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                END_STATUS_STRONG => Ok(Self::Strong),
                _ => Err(ValueError::new(ErrorKind::UnknownTag)),
            },
            _ => Err(wrong_kind()),
        }
    }
}

impl ToValue for IdStrength {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Strong => ID_STRENGTH_STRONG,
            Self::Weak => ID_STRENGTH_WEAK,
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for IdStrength {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                ID_STRENGTH_STRONG => Ok(Self::Strong),
                ID_STRENGTH_WEAK => Ok(Self::Weak),
                _ => Err(ValueError::new(ErrorKind::UnknownTag)),
            },
            _ => Err(wrong_kind()),
        }
    }
}
