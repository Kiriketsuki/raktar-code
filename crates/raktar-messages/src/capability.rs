use crate::messages::{push_text, required, wrong_kind};
use crate::value::{ErrorKind, FromValue, ToValue, Value, ValueError};

const END_STATUS_STRONG: &str = "strong";
const ID_STRENGTH_STRONG: &str = "strong";
const ID_STRENGTH_WEAK: &str = "weak";

fn push_bool(fields: &mut Vec<(String, Value)>, name: &str, value: bool) {
    fields.push((name.to_string(), Value::Bool(value)));
}

fn push_value(fields: &mut Vec<(String, Value)>, name: &str, value: Value) {
    fields.push((name.to_string(), value));
}

/// Capability report of a provider worker (spec 05 B3, B4, B5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityReport {
    pub sessions: SessionCapabilities,
    pub conversations: ConversationCapabilities,
    pub turns: TurnCapabilities,
    pub streaming: StreamingCapabilities,
    pub tools: ToolCapabilities,
    pub approvals: ApprovalCapabilities,
    pub planning: PlanningCapabilities,
    pub subagents: SubagentCapabilities,
    pub context: ContextCapabilities,
    pub checkpoints: CheckpointCapabilities,
    pub identity: IdentityCapabilities,
    pub policy: PolicyCapability,
}

/// Capabilities reported for one thread (spec 05 B3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadCapabilitiesRecord {
    pub thread_id: String,
    pub capability_report: CapabilityReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCapabilities {
    pub many_conversations_per_worker: bool,
    pub model_switch: bool,
    pub provider_switch_with_handoff: bool,
    pub permission_mode_switch: bool,
    pub pending_requests_across_restart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCapabilities {
    pub empty_conversation: bool,
    pub snapshot_read: bool,
    pub rollback_through_fresh_session: bool,
    pub fork: bool,
    pub fork_from_turn: bool,
    pub native_id_exposed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnCapabilities {
    pub native_turn_id: bool,
    pub start_and_end_events: bool,
    pub interrupt: bool,
    pub native_resume: bool,
    pub active_steering: bool,
    pub steer_by_interrupt_and_restart: bool,
    pub queued_messages: bool,
    pub end_status_quality: EndStatusQuality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndStatusQuality {
    Strong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamingCapabilities {
    pub assistant_text: bool,
    pub reasoning: bool,
    pub tool_output: bool,
    pub plan_text: bool,
    pub message_completion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCapabilities {
    pub item_ids: bool,
    pub start_completion_output_events: bool,
    pub mcp_tools: bool,
    pub dynamic_callbacks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCapabilities {
    pub command: bool,
    pub file_read: bool,
    pub file_change: bool,
    pub patch: bool,
    pub native_request_ids: bool,
    pub live_only_callbacks: bool,
    pub subagent_origin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanningCapabilities {
    pub plan_updates: bool,
    pub todo_list: bool,
    pub structured_questions: bool,
    pub proposed_plan: bool,
    pub plan_delta_item_ids: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentCapabilities {
    pub spawn: bool,
    pub nested: bool,
    pub message: bool,
    pub cancel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextCapabilities {
    pub system_and_developer_context: bool,
    pub synthetic_user_context: bool,
    pub summaries: bool,
    pub handoff_summaries: bool,
    pub delta_thread_handoff: bool,
    pub full_thread_handoff: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointCapabilities {
    pub app_filesystem_checkpoint: bool,
    pub nested_scopes: bool,
    pub agent_conversation_rollback: bool,
    pub agent_rollback_returns_snapshot: bool,
    pub agent_reads_snapshot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityCapabilities {
    pub conversation_id: IdStrength,
    pub turn_id: IdStrength,
    pub item_id: IdStrength,
    pub request_id: IdStrength,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdStrength {
    Strong,
    Weak,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyCapability {
    pub permission_policy_enforced_at_client_boundary: bool,
}

impl CapabilityReport {
    /// ACP driver base report from spec 05 Data.
    pub fn acp_base() -> Self {
        Self {
            sessions: base_sessions(),
            conversations: base_conversations(),
            turns: base_turns(),
            streaming: base_streaming(),
            tools: base_tools(),
            approvals: base_approvals(),
            planning: base_planning(),
            subagents: base_subagents(),
            context: base_context(),
            checkpoints: base_checkpoints(),
            identity: base_identity(),
            policy: base_policy(),
        }
    }
}

fn base_sessions() -> SessionCapabilities {
    SessionCapabilities {
        many_conversations_per_worker: false,
        model_switch: false,
        provider_switch_with_handoff: true,
        permission_mode_switch: false,
        pending_requests_across_restart: false,
    }
}

fn base_conversations() -> ConversationCapabilities {
    ConversationCapabilities {
        empty_conversation: true,
        snapshot_read: false,
        rollback_through_fresh_session: true,
        fork: false,
        fork_from_turn: false,
        native_id_exposed: true,
    }
}

fn base_turns() -> TurnCapabilities {
    TurnCapabilities {
        native_turn_id: false,
        start_and_end_events: true,
        interrupt: true,
        native_resume: false,
        active_steering: false,
        steer_by_interrupt_and_restart: true,
        queued_messages: true,
        end_status_quality: EndStatusQuality::Strong,
    }
}

fn base_streaming() -> StreamingCapabilities {
    StreamingCapabilities {
        assistant_text: true,
        reasoning: true,
        tool_output: true,
        plan_text: false,
        message_completion: true,
    }
}

fn base_tools() -> ToolCapabilities {
    ToolCapabilities {
        item_ids: true,
        start_completion_output_events: true,
        mcp_tools: false,
        dynamic_callbacks: false,
    }
}

fn base_approvals() -> ApprovalCapabilities {
    ApprovalCapabilities {
        command: true,
        file_read: true,
        file_change: true,
        patch: false,
        native_request_ids: false,
        live_only_callbacks: true,
        subagent_origin: false,
    }
}

fn base_planning() -> PlanningCapabilities {
    PlanningCapabilities {
        plan_updates: true,
        todo_list: true,
        structured_questions: true,
        proposed_plan: false,
        plan_delta_item_ids: false,
    }
}

fn base_subagents() -> SubagentCapabilities {
    SubagentCapabilities {
        spawn: false,
        nested: false,
        message: false,
        cancel: false,
    }
}

fn base_context() -> ContextCapabilities {
    ContextCapabilities {
        system_and_developer_context: false,
        synthetic_user_context: true,
        summaries: true,
        handoff_summaries: true,
        delta_thread_handoff: true,
        full_thread_handoff: true,
    }
}

fn base_checkpoints() -> CheckpointCapabilities {
    CheckpointCapabilities {
        app_filesystem_checkpoint: true,
        nested_scopes: true,
        agent_conversation_rollback: false,
        agent_rollback_returns_snapshot: true,
        agent_reads_snapshot: false,
    }
}

fn base_identity() -> IdentityCapabilities {
    IdentityCapabilities {
        conversation_id: IdStrength::Strong,
        turn_id: IdStrength::Weak,
        item_id: IdStrength::Weak,
        request_id: IdStrength::Weak,
    }
}

fn base_policy() -> PolicyCapability {
    PolicyCapability {
        permission_policy_enforced_at_client_boundary: true,
    }
}

impl ToValue for CapabilityReport {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_value(&mut fields, "sessions", self.sessions.to_value());
        push_value(&mut fields, "conversations", self.conversations.to_value());
        push_value(&mut fields, "turns", self.turns.to_value());
        push_value(&mut fields, "streaming", self.streaming.to_value());
        push_value(&mut fields, "tools", self.tools.to_value());
        push_value(&mut fields, "approvals", self.approvals.to_value());
        push_value(&mut fields, "planning", self.planning.to_value());
        push_value(&mut fields, "subagents", self.subagents.to_value());
        push_value(&mut fields, "context", self.context.to_value());
        push_value(&mut fields, "checkpoints", self.checkpoints.to_value());
        push_value(&mut fields, "identity", self.identity.to_value());
        push_value(&mut fields, "policy", self.policy.to_value());
        Value::Record(fields)
    }
}

impl FromValue for CapabilityReport {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            sessions: required(&value, "sessions")?,
            conversations: required(&value, "conversations")?,
            turns: required(&value, "turns")?,
            streaming: required(&value, "streaming")?,
            tools: required(&value, "tools")?,
            approvals: required(&value, "approvals")?,
            planning: required(&value, "planning")?,
            subagents: required(&value, "subagents")?,
            context: required(&value, "context")?,
            checkpoints: required(&value, "checkpoints")?,
            identity: required(&value, "identity")?,
            policy: required(&value, "policy")?,
        })
    }
}

impl ToValue for ThreadCapabilitiesRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_value(
            &mut fields,
            "capability_report",
            self.capability_report.to_value(),
        );
        Value::Record(fields)
    }
}

impl FromValue for ThreadCapabilitiesRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            thread_id: required(&value, "thread_id")?,
            capability_report: required(&value, "capability_report")?,
        })
    }
}

impl ToValue for SessionCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(
            &mut fields,
            "many_conversations_per_worker",
            self.many_conversations_per_worker,
        );
        push_bool(&mut fields, "model_switch", self.model_switch);
        push_bool(
            &mut fields,
            "provider_switch_with_handoff",
            self.provider_switch_with_handoff,
        );
        push_bool(
            &mut fields,
            "permission_mode_switch",
            self.permission_mode_switch,
        );
        push_bool(
            &mut fields,
            "pending_requests_across_restart",
            self.pending_requests_across_restart,
        );
        Value::Record(fields)
    }
}

impl FromValue for SessionCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            many_conversations_per_worker: required(&value, "many_conversations_per_worker")?,
            model_switch: required(&value, "model_switch")?,
            provider_switch_with_handoff: required(&value, "provider_switch_with_handoff")?,
            permission_mode_switch: required(&value, "permission_mode_switch")?,
            pending_requests_across_restart: required(&value, "pending_requests_across_restart")?,
        })
    }
}

impl ToValue for ConversationCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "empty_conversation", self.empty_conversation);
        push_bool(&mut fields, "snapshot_read", self.snapshot_read);
        push_bool(
            &mut fields,
            "rollback_through_fresh_session",
            self.rollback_through_fresh_session,
        );
        push_bool(&mut fields, "fork", self.fork);
        push_bool(&mut fields, "fork_from_turn", self.fork_from_turn);
        push_bool(&mut fields, "native_id_exposed", self.native_id_exposed);
        Value::Record(fields)
    }
}

impl FromValue for ConversationCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            empty_conversation: required(&value, "empty_conversation")?,
            snapshot_read: required(&value, "snapshot_read")?,
            rollback_through_fresh_session: required(&value, "rollback_through_fresh_session")?,
            fork: required(&value, "fork")?,
            fork_from_turn: required(&value, "fork_from_turn")?,
            native_id_exposed: required(&value, "native_id_exposed")?,
        })
    }
}

impl ToValue for TurnCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "native_turn_id", self.native_turn_id);
        push_bool(
            &mut fields,
            "start_and_end_events",
            self.start_and_end_events,
        );
        push_bool(&mut fields, "interrupt", self.interrupt);
        push_bool(&mut fields, "native_resume", self.native_resume);
        push_bool(&mut fields, "active_steering", self.active_steering);
        push_bool(
            &mut fields,
            "steer_by_interrupt_and_restart",
            self.steer_by_interrupt_and_restart,
        );
        push_bool(&mut fields, "queued_messages", self.queued_messages);
        push_value(
            &mut fields,
            "end_status_quality",
            self.end_status_quality.to_value(),
        );
        Value::Record(fields)
    }
}

impl FromValue for TurnCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            native_turn_id: required(&value, "native_turn_id")?,
            start_and_end_events: required(&value, "start_and_end_events")?,
            interrupt: required(&value, "interrupt")?,
            native_resume: required(&value, "native_resume")?,
            active_steering: required(&value, "active_steering")?,
            steer_by_interrupt_and_restart: required(&value, "steer_by_interrupt_and_restart")?,
            queued_messages: required(&value, "queued_messages")?,
            end_status_quality: required(&value, "end_status_quality")?,
        })
    }
}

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

impl ToValue for StreamingCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "assistant_text", self.assistant_text);
        push_bool(&mut fields, "reasoning", self.reasoning);
        push_bool(&mut fields, "tool_output", self.tool_output);
        push_bool(&mut fields, "plan_text", self.plan_text);
        push_bool(&mut fields, "message_completion", self.message_completion);
        Value::Record(fields)
    }
}

impl FromValue for StreamingCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            assistant_text: required(&value, "assistant_text")?,
            reasoning: required(&value, "reasoning")?,
            tool_output: required(&value, "tool_output")?,
            plan_text: required(&value, "plan_text")?,
            message_completion: required(&value, "message_completion")?,
        })
    }
}

impl ToValue for ToolCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "item_ids", self.item_ids);
        push_bool(
            &mut fields,
            "start_completion_output_events",
            self.start_completion_output_events,
        );
        push_bool(&mut fields, "mcp_tools", self.mcp_tools);
        push_bool(&mut fields, "dynamic_callbacks", self.dynamic_callbacks);
        Value::Record(fields)
    }
}

impl FromValue for ToolCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            item_ids: required(&value, "item_ids")?,
            start_completion_output_events: required(&value, "start_completion_output_events")?,
            mcp_tools: required(&value, "mcp_tools")?,
            dynamic_callbacks: required(&value, "dynamic_callbacks")?,
        })
    }
}

impl ToValue for ApprovalCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "command", self.command);
        push_bool(&mut fields, "file_read", self.file_read);
        push_bool(&mut fields, "file_change", self.file_change);
        push_bool(&mut fields, "patch", self.patch);
        push_bool(&mut fields, "native_request_ids", self.native_request_ids);
        push_bool(&mut fields, "live_only_callbacks", self.live_only_callbacks);
        push_bool(&mut fields, "subagent_origin", self.subagent_origin);
        Value::Record(fields)
    }
}

impl FromValue for ApprovalCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            command: required(&value, "command")?,
            file_read: required(&value, "file_read")?,
            file_change: required(&value, "file_change")?,
            patch: required(&value, "patch")?,
            native_request_ids: required(&value, "native_request_ids")?,
            live_only_callbacks: required(&value, "live_only_callbacks")?,
            subagent_origin: required(&value, "subagent_origin")?,
        })
    }
}

impl ToValue for PlanningCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "plan_updates", self.plan_updates);
        push_bool(&mut fields, "todo_list", self.todo_list);
        push_bool(
            &mut fields,
            "structured_questions",
            self.structured_questions,
        );
        push_bool(&mut fields, "proposed_plan", self.proposed_plan);
        push_bool(&mut fields, "plan_delta_item_ids", self.plan_delta_item_ids);
        Value::Record(fields)
    }
}

impl FromValue for PlanningCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            plan_updates: required(&value, "plan_updates")?,
            todo_list: required(&value, "todo_list")?,
            structured_questions: required(&value, "structured_questions")?,
            proposed_plan: required(&value, "proposed_plan")?,
            plan_delta_item_ids: required(&value, "plan_delta_item_ids")?,
        })
    }
}

impl ToValue for SubagentCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(&mut fields, "spawn", self.spawn);
        push_bool(&mut fields, "nested", self.nested);
        push_bool(&mut fields, "message", self.message);
        push_bool(&mut fields, "cancel", self.cancel);
        Value::Record(fields)
    }
}

impl FromValue for SubagentCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            spawn: required(&value, "spawn")?,
            nested: required(&value, "nested")?,
            message: required(&value, "message")?,
            cancel: required(&value, "cancel")?,
        })
    }
}

impl ToValue for ContextCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(
            &mut fields,
            "system_and_developer_context",
            self.system_and_developer_context,
        );
        push_bool(
            &mut fields,
            "synthetic_user_context",
            self.synthetic_user_context,
        );
        push_bool(&mut fields, "summaries", self.summaries);
        push_bool(&mut fields, "handoff_summaries", self.handoff_summaries);
        push_bool(
            &mut fields,
            "delta_thread_handoff",
            self.delta_thread_handoff,
        );
        push_bool(&mut fields, "full_thread_handoff", self.full_thread_handoff);
        Value::Record(fields)
    }
}

impl FromValue for ContextCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            system_and_developer_context: required(&value, "system_and_developer_context")?,
            synthetic_user_context: required(&value, "synthetic_user_context")?,
            summaries: required(&value, "summaries")?,
            handoff_summaries: required(&value, "handoff_summaries")?,
            delta_thread_handoff: required(&value, "delta_thread_handoff")?,
            full_thread_handoff: required(&value, "full_thread_handoff")?,
        })
    }
}

impl ToValue for CheckpointCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(
            &mut fields,
            "app_filesystem_checkpoint",
            self.app_filesystem_checkpoint,
        );
        push_bool(&mut fields, "nested_scopes", self.nested_scopes);
        push_bool(
            &mut fields,
            "agent_conversation_rollback",
            self.agent_conversation_rollback,
        );
        push_bool(
            &mut fields,
            "agent_rollback_returns_snapshot",
            self.agent_rollback_returns_snapshot,
        );
        push_bool(
            &mut fields,
            "agent_reads_snapshot",
            self.agent_reads_snapshot,
        );
        Value::Record(fields)
    }
}

impl FromValue for CheckpointCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            app_filesystem_checkpoint: required(&value, "app_filesystem_checkpoint")?,
            nested_scopes: required(&value, "nested_scopes")?,
            agent_conversation_rollback: required(&value, "agent_conversation_rollback")?,
            agent_rollback_returns_snapshot: required(&value, "agent_rollback_returns_snapshot")?,
            agent_reads_snapshot: required(&value, "agent_reads_snapshot")?,
        })
    }
}

impl ToValue for IdentityCapabilities {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_value(
            &mut fields,
            "conversation_id",
            self.conversation_id.to_value(),
        );
        push_value(&mut fields, "turn_id", self.turn_id.to_value());
        push_value(&mut fields, "item_id", self.item_id.to_value());
        push_value(&mut fields, "request_id", self.request_id.to_value());
        Value::Record(fields)
    }
}

impl FromValue for IdentityCapabilities {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            conversation_id: required(&value, "conversation_id")?,
            turn_id: required(&value, "turn_id")?,
            item_id: required(&value, "item_id")?,
            request_id: required(&value, "request_id")?,
        })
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

impl ToValue for PolicyCapability {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_bool(
            &mut fields,
            "permission_policy_enforced_at_client_boundary",
            self.permission_policy_enforced_at_client_boundary,
        );
        Value::Record(fields)
    }
}

impl FromValue for PolicyCapability {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            permission_policy_enforced_at_client_boundary: required(
                &value,
                "permission_policy_enforced_at_client_boundary",
            )?,
        })
    }
}
