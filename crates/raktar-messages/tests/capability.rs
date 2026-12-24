use raktar_messages::{
    CapabilityReport, EndStatusQuality, ErrorKind, FromValue, IdStrength, MessageError,
    ThreadCapabilitiesRecord, ToValue, VALUE_VERSION, from_text, to_text,
};

fn round_trip<T>(value: &T)
where
    T: ToValue + FromValue + PartialEq + std::fmt::Debug,
{
    let text = to_text(value).expect("encode");
    assert!(text.starts_with(&format!("rkm1 {VALUE_VERSION} ")));
    let decoded: T = from_text(&text).expect("decode");
    assert_eq!(decoded, *value);
}

fn assert_base_sessions_and_turns(report: &CapabilityReport) {
    assert!(!report.sessions.many_conversations_per_worker);
    assert!(!report.sessions.model_switch);
    assert!(report.sessions.provider_switch_with_handoff);
    assert!(!report.sessions.permission_mode_switch);
    assert!(!report.sessions.pending_requests_across_restart);

    assert!(report.conversations.empty_conversation);
    assert!(!report.conversations.snapshot_read);
    assert!(report.conversations.rollback_through_fresh_session);
    assert!(!report.conversations.fork);
    assert!(!report.conversations.fork_from_turn);
    assert!(report.conversations.native_id_exposed);

    assert!(!report.turns.native_turn_id);
    assert!(report.turns.start_and_end_events);
    assert!(report.turns.interrupt);
    assert!(!report.turns.native_resume);
    assert!(!report.turns.active_steering);
    assert!(report.turns.steer_by_interrupt_and_restart);
    assert!(report.turns.queued_messages);
    assert_eq!(report.turns.end_status_quality, EndStatusQuality::Strong);
}

fn assert_base_streaming_tools_and_approvals(report: &CapabilityReport) {
    assert!(report.streaming.assistant_text);
    assert!(report.streaming.reasoning);
    assert!(report.streaming.tool_output);
    assert!(!report.streaming.plan_text);
    assert!(report.streaming.message_completion);

    assert!(report.tools.item_ids);
    assert!(report.tools.start_completion_output_events);
    assert!(!report.tools.mcp_tools);
    assert!(!report.tools.dynamic_callbacks);

    assert!(report.approvals.command);
    assert!(report.approvals.file_read);
    assert!(report.approvals.file_change);
    assert!(!report.approvals.patch);
    assert!(!report.approvals.native_request_ids);
    assert!(report.approvals.live_only_callbacks);
    assert!(!report.approvals.subagent_origin);
}

fn assert_base_planning_subagents_and_context(report: &CapabilityReport) {
    assert!(report.planning.plan_updates);
    assert!(report.planning.todo_list);
    assert!(report.planning.structured_questions);
    assert!(!report.planning.proposed_plan);
    assert!(!report.planning.plan_delta_item_ids);

    assert!(!report.subagents.spawn);
    assert!(!report.subagents.nested);
    assert!(!report.subagents.message);
    assert!(!report.subagents.cancel);

    assert!(!report.context.system_and_developer_context);
    assert!(report.context.synthetic_user_context);
    assert!(report.context.summaries);
    assert!(report.context.handoff_summaries);
    assert!(report.context.delta_thread_handoff);
    assert!(report.context.full_thread_handoff);
}

fn assert_base_checkpoints_identity_and_policy(report: &CapabilityReport) {
    assert!(report.checkpoints.app_filesystem_checkpoint);
    assert!(report.checkpoints.nested_scopes);
    assert!(!report.checkpoints.agent_conversation_rollback);
    assert!(report.checkpoints.agent_rollback_returns_snapshot);
    assert!(!report.checkpoints.agent_reads_snapshot);

    assert_eq!(report.identity.conversation_id, IdStrength::Strong);
    assert_eq!(report.identity.turn_id, IdStrength::Weak);
    assert_eq!(report.identity.item_id, IdStrength::Weak);
    assert_eq!(report.identity.request_id, IdStrength::Weak);

    assert!(report.policy.permission_policy_enforced_at_client_boundary);
}

#[test]
fn a2_b5_acp_base_capability_report_round_trips() {
    let report = CapabilityReport::acp_base();
    assert_base_sessions_and_turns(&report);
    assert_base_streaming_tools_and_approvals(&report);
    assert_base_planning_subagents_and_context(&report);
    assert_base_checkpoints_identity_and_policy(&report);
    round_trip(&report);
}

#[test]
fn b3_b4_custom_capability_report_and_thread_record_round_trip() {
    let mut report = CapabilityReport::acp_base();
    report.turns.active_steering = true;
    report.turns.steer_by_interrupt_and_restart = false;
    report.turns.queued_messages = false;
    report.turns.interrupt = false;
    report.sessions.model_switch = true;
    report.conversations.snapshot_read = true;
    report.conversations.fork = true;
    report.tools.mcp_tools = true;
    report.checkpoints.agent_reads_snapshot = true;
    round_trip(&report);

    let record = ThreadCapabilitiesRecord {
        thread_id: "thread-1".to_string(),
        capability_report: report,
    };
    round_trip(&record);
}

#[test]
fn capability_enums_reject_unknown_tags() {
    let text = format!("rkm1 {VALUE_VERSION} \"unknown\"");
    let end_err = from_text::<EndStatusQuality>(&text).expect_err("unknown end status quality");
    let MessageError::Value(value_error) = end_err else {
        panic!("unknown end status quality must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::UnknownTag);

    let id_err = from_text::<IdStrength>(&text).expect_err("unknown id strength");
    let MessageError::Value(value_error) = id_err else {
        panic!("unknown id strength must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::UnknownTag);
}
