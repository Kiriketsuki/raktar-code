//! ACP driver base capability report and worker values.

/// Capability report of the ACP driver.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AgentSupport {
    pub load_session: bool,
    pub resume: bool,
    pub fork: bool,
    pub delete: bool,
    pub close: bool,
}

impl CapabilityReport {
    /// ACP driver base report from spec 05 Data.
    pub fn base() -> Self {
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

    pub(crate) fn with_agent(mut self, support: AgentSupport) -> Self {
        self.conversations.snapshot_read = support.load_session;
        self.conversations.fork = support.fork;
        self.checkpoints.agent_reads_snapshot = support.load_session;
        self
    }

    pub(crate) fn with_session(mut self, offers_model_choice: bool) -> Self {
        self.sessions.model_switch = offers_model_choice;
        self.tools.mcp_tools = true;
        self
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
