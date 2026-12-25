use raktar_core::{ApprovalRequestEndReason, ChangedPaths, RequestKind, ToolKind};
use raktar_messages::{FailureItem, TurnStartRequest};
use raktar_provider_acp::CapabilityReport;

pub use raktar_provider_acp::{
    ActivityBody, ActivityItemChange as ProviderActivityItem, ActivityKind, ActivityStatus,
    PlanStep, PlanStepState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerStatus {
    Ready,
    Stopped,
    Error,
}

/// Spec 05 Data: provider worker record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderWorkerRecord {
    pub id: String,
    pub configured_provider: String,
    pub driver: String,
    pub status: WorkerStatus,
    pub folder: String,
    pub model: Option<String>,
    pub capability_report: CapabilityReport,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationStatus {
    Reserved,
    Idle,
    Active,
    Error,
}

/// Spec 05 Data: provider conversation record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConversationRecord {
    pub id: String,
    pub thread_id: String,
    pub configured_provider: String,
    pub worker_id: Option<String>,
    pub native_conversation_id: Option<String>,
    pub status: ConversationStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderTurnStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

/// Spec 05 Data: turn record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRecord {
    pub id: String,
    pub conversation_id: String,
    pub ordinal: u64,
    pub status: ProviderTurnStatus,
    pub started_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalStatus {
    Pending,
    Resolved,
    Cancelled,
    Expired,
}

/// Pending or ended approval request as the worker records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestRecord {
    pub request_id: String,
    pub thread_id: String,
    pub worker_id: String,
    pub turn_id: String,
    pub kind: RequestKind,
    pub tool_kind: ToolKind,
    pub prompt: String,
    pub reason: Option<String>,
    pub changed_paths: ChangedPaths,
    pub against_paths: ChangedPaths,
    pub readable_paths: Vec<String>,
    pub paths_unknown: bool,
    pub tool_item_id: Option<String>,
    pub status: ApprovalStatus,
}

/// Plain event published by the provider worker system for tests and callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderEvent {
    WorkerChanged(ProviderWorkerRecord),
    ConversationChanged(ProviderConversationRecord),
    TurnChanged(TurnRecord),
    Activity {
        thread_id: String,
        conversation_id: String,
        turn_id: String,
        item: ProviderActivityItem,
    },
    ApprovalRequested(ApprovalRequestRecord),
    ApprovalResolved {
        request_id: String,
    },
    ApprovalCancelled {
        request_id: String,
    },
    ApprovalExpired {
        request_id: String,
    },
    TurnEnded {
        thread_id: String,
        conversation_id: String,
        turn_id: String,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
    },
}

/// Provider results that enter the command task through the bounded inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderInput {
    ConversationOpened {
        thread_id: String,
        run_id: String,
        native_conversation_id: String,
        capability_report: Option<raktar_messages::CapabilityReport>,
        replace_existing: bool,
    },
    CapabilitiesReported {
        thread_id: String,
        capability_report: raktar_messages::CapabilityReport,
    },
    TurnStarted {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        provider_conversation_id: String,
    },
    Activity {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        turn_id: String,
        item: ProviderActivityItem,
    },
    ApprovalRequested {
        thread_id: String,
        run_id: String,
        request_id: String,
        turn_id: String,
        tool_item_id: Option<String>,
        kind: String,
        detail: String,
        paths_unknown: bool,
        reason: Option<String>,
    },
    ApprovalEnded {
        thread_id: String,
        request_id: String,
        reason: ApprovalRequestEndReason,
    },
    TurnEnded {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        status: ProviderTurnStatus,
    },
    TurnStartFailed {
        run_id: String,
        attempt_id: String,
        error: FailureItem,
    },
}

/// Snapshot of the plain records the provider workers keep.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderSnapshot {
    pub workers: Vec<ProviderWorkerRecord>,
    pub conversations: Vec<ProviderConversationRecord>,
    pub turns: Vec<TurnRecord>,
    pub approvals: Vec<ApprovalRequestRecord>,
}

#[derive(Debug, Clone)]
pub(super) struct TurnContext {
    pub request: TurnStartRequest,
    pub turn_id: String,
    pub conversation_id: String,
    pub ordinal: u64,
    pub started_at: String,
}

pub(super) fn map_capability_report(
    report: &CapabilityReport,
) -> raktar_messages::CapabilityReport {
    raktar_messages::CapabilityReport {
        sessions: map_sessions(&report.sessions),
        conversations: map_conversations(&report.conversations),
        turns: map_turns(&report.turns),
        streaming: map_streaming(&report.streaming),
        tools: map_tools(&report.tools),
        approvals: map_approvals(&report.approvals),
        planning: map_planning(&report.planning),
        subagents: map_subagents(&report.subagents),
        context: map_context(&report.context),
        checkpoints: map_checkpoints(&report.checkpoints),
        identity: map_identity(&report.identity),
        policy: map_policy(&report.policy),
    }
}

fn map_sessions(
    value: &raktar_provider_acp::SessionCapabilities,
) -> raktar_messages::SessionCapabilities {
    raktar_messages::SessionCapabilities {
        many_conversations_per_worker: value.many_conversations_per_worker,
        model_switch: value.model_switch,
        provider_switch_with_handoff: value.provider_switch_with_handoff,
        permission_mode_switch: value.permission_mode_switch,
        pending_requests_across_restart: value.pending_requests_across_restart,
    }
}

fn map_conversations(
    value: &raktar_provider_acp::ConversationCapabilities,
) -> raktar_messages::ConversationCapabilities {
    raktar_messages::ConversationCapabilities {
        empty_conversation: value.empty_conversation,
        snapshot_read: value.snapshot_read,
        rollback_through_fresh_session: value.rollback_through_fresh_session,
        fork: value.fork,
        fork_from_turn: value.fork_from_turn,
        native_id_exposed: value.native_id_exposed,
    }
}

fn map_turns(value: &raktar_provider_acp::TurnCapabilities) -> raktar_messages::TurnCapabilities {
    raktar_messages::TurnCapabilities {
        native_turn_id: value.native_turn_id,
        start_and_end_events: value.start_and_end_events,
        interrupt: value.interrupt,
        native_resume: value.native_resume,
        active_steering: value.active_steering,
        steer_by_interrupt_and_restart: value.steer_by_interrupt_and_restart,
        queued_messages: value.queued_messages,
        end_status_quality: map_end_status_quality(value.end_status_quality),
    }
}

fn map_end_status_quality(
    value: raktar_provider_acp::EndStatusQuality,
) -> raktar_messages::EndStatusQuality {
    match value {
        raktar_provider_acp::EndStatusQuality::Strong => raktar_messages::EndStatusQuality::Strong,
    }
}

fn map_streaming(
    value: &raktar_provider_acp::StreamingCapabilities,
) -> raktar_messages::StreamingCapabilities {
    raktar_messages::StreamingCapabilities {
        assistant_text: value.assistant_text,
        reasoning: value.reasoning,
        tool_output: value.tool_output,
        plan_text: value.plan_text,
        message_completion: value.message_completion,
    }
}

fn map_tools(value: &raktar_provider_acp::ToolCapabilities) -> raktar_messages::ToolCapabilities {
    raktar_messages::ToolCapabilities {
        item_ids: value.item_ids,
        start_completion_output_events: value.start_completion_output_events,
        mcp_tools: value.mcp_tools,
        dynamic_callbacks: value.dynamic_callbacks,
    }
}

fn map_approvals(
    value: &raktar_provider_acp::ApprovalCapabilities,
) -> raktar_messages::ApprovalCapabilities {
    raktar_messages::ApprovalCapabilities {
        command: value.command,
        file_read: value.file_read,
        file_change: value.file_change,
        patch: value.patch,
        native_request_ids: value.native_request_ids,
        live_only_callbacks: value.live_only_callbacks,
        subagent_origin: value.subagent_origin,
    }
}

fn map_planning(
    value: &raktar_provider_acp::PlanningCapabilities,
) -> raktar_messages::PlanningCapabilities {
    raktar_messages::PlanningCapabilities {
        plan_updates: value.plan_updates,
        todo_list: value.todo_list,
        structured_questions: value.structured_questions,
        proposed_plan: value.proposed_plan,
        plan_delta_item_ids: value.plan_delta_item_ids,
    }
}

fn map_subagents(
    value: &raktar_provider_acp::SubagentCapabilities,
) -> raktar_messages::SubagentCapabilities {
    raktar_messages::SubagentCapabilities {
        spawn: value.spawn,
        nested: value.nested,
        message: value.message,
        cancel: value.cancel,
    }
}

fn map_context(
    value: &raktar_provider_acp::ContextCapabilities,
) -> raktar_messages::ContextCapabilities {
    raktar_messages::ContextCapabilities {
        system_and_developer_context: value.system_and_developer_context,
        synthetic_user_context: value.synthetic_user_context,
        summaries: value.summaries,
        handoff_summaries: value.handoff_summaries,
        delta_thread_handoff: value.delta_thread_handoff,
        full_thread_handoff: value.full_thread_handoff,
    }
}

fn map_checkpoints(
    value: &raktar_provider_acp::CheckpointCapabilities,
) -> raktar_messages::CheckpointCapabilities {
    raktar_messages::CheckpointCapabilities {
        app_filesystem_checkpoint: value.app_filesystem_checkpoint,
        nested_scopes: value.nested_scopes,
        agent_conversation_rollback: value.agent_conversation_rollback,
        agent_rollback_returns_snapshot: value.agent_rollback_returns_snapshot,
        agent_reads_snapshot: value.agent_reads_snapshot,
    }
}

fn map_identity(
    value: &raktar_provider_acp::IdentityCapabilities,
) -> raktar_messages::IdentityCapabilities {
    raktar_messages::IdentityCapabilities {
        conversation_id: map_id_strength(value.conversation_id),
        turn_id: map_id_strength(value.turn_id),
        item_id: map_id_strength(value.item_id),
        request_id: map_id_strength(value.request_id),
    }
}

fn map_id_strength(value: raktar_provider_acp::IdStrength) -> raktar_messages::IdStrength {
    match value {
        raktar_provider_acp::IdStrength::Strong => raktar_messages::IdStrength::Strong,
        raktar_provider_acp::IdStrength::Weak => raktar_messages::IdStrength::Weak,
    }
}

fn map_policy(value: &raktar_provider_acp::PolicyCapability) -> raktar_messages::PolicyCapability {
    raktar_messages::PolicyCapability {
        permission_policy_enforced_at_client_boundary: value
            .permission_policy_enforced_at_client_boundary,
    }
}
