mod support;

use std::path::Path;
use std::time::Duration;

use raktar_provider_acp::{
    AcpOptions, CANCELLED_STOP_WAIT, CapabilityReport, EndStatusQuality, INITIALIZE_TIMEOUT,
    IdStrength, SESSION_DELETE_TIMEOUT, SESSION_LOAD_TIMEOUT, SESSION_NEW_TIMEOUT,
    SESSION_RESUME_TIMEOUT, STOP_CONFIRMATION_TIMEOUT,
};

use support::scripted::{ScriptOptions, flat_model_options, run_scripted_scenario};

#[test]
fn base_capability_report_matches_spec_data() {
    let report = CapabilityReport::base();
    assert_sessions(&report);
    assert_conversations_and_turns(&report);
    assert_streaming_and_tools(&report);
    assert_approvals_and_planning(&report);
    assert_context_and_checkpoints(&report);
    assert_identity_and_policy(&report);
}

fn assert_sessions(report: &CapabilityReport) {
    assert!(!report.sessions.many_conversations_per_worker);
    assert!(!report.sessions.model_switch);
    assert!(report.sessions.provider_switch_with_handoff);
    assert!(!report.sessions.permission_mode_switch);
    assert!(!report.sessions.pending_requests_across_restart);
}

fn assert_conversations_and_turns(report: &CapabilityReport) {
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

fn assert_streaming_and_tools(report: &CapabilityReport) {
    assert!(report.streaming.assistant_text);
    assert!(report.streaming.reasoning);
    assert!(report.streaming.tool_output);
    assert!(!report.streaming.plan_text);
    assert!(report.streaming.message_completion);

    assert!(report.tools.item_ids);
    assert!(report.tools.start_completion_output_events);
    assert!(!report.tools.mcp_tools);
    assert!(!report.tools.dynamic_callbacks);
}

fn assert_approvals_and_planning(report: &CapabilityReport) {
    assert!(report.approvals.command);
    assert!(report.approvals.file_read);
    assert!(report.approvals.file_change);
    assert!(!report.approvals.patch);
    assert!(!report.approvals.native_request_ids);
    assert!(report.approvals.live_only_callbacks);
    assert!(!report.approvals.subagent_origin);

    assert!(report.planning.plan_updates);
    assert!(report.planning.todo_list);
    assert!(report.planning.structured_questions);
    assert!(!report.planning.proposed_plan);
    assert!(!report.planning.plan_delta_item_ids);
}

fn assert_context_and_checkpoints(report: &CapabilityReport) {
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

    assert!(report.checkpoints.app_filesystem_checkpoint);
    assert!(report.checkpoints.nested_scopes);
    assert!(!report.checkpoints.agent_conversation_rollback);
    assert!(report.checkpoints.agent_rollback_returns_snapshot);
    assert!(!report.checkpoints.agent_reads_snapshot);
}

fn assert_identity_and_policy(report: &CapabilityReport) {
    assert_eq!(report.identity.conversation_id, IdStrength::Strong);
    assert_eq!(report.identity.turn_id, IdStrength::Weak);
    assert_eq!(report.identity.item_id, IdStrength::Weak);
    assert_eq!(report.identity.request_id, IdStrength::Weak);
    assert!(report.policy.permission_policy_enforced_at_client_boundary);
}

#[test]
fn timeout_defaults_match_spec_values() {
    assert_eq!(INITIALIZE_TIMEOUT, Duration::from_secs(90));
    assert_eq!(SESSION_NEW_TIMEOUT, Duration::from_secs(90));
    assert_eq!(SESSION_LOAD_TIMEOUT, Duration::from_secs(90));
    assert_eq!(SESSION_RESUME_TIMEOUT, Duration::from_secs(90));
    assert_eq!(SESSION_DELETE_TIMEOUT, Duration::from_secs(5));
    assert_eq!(STOP_CONFIRMATION_TIMEOUT, Duration::from_secs(10));
    assert_eq!(CANCELLED_STOP_WAIT, Duration::from_secs(3));
    let options = AcpOptions::default();
    assert_eq!(options.initialize_timeout, INITIALIZE_TIMEOUT);
    assert_eq!(options.new_session_timeout, SESSION_NEW_TIMEOUT);
    assert_eq!(options.load_session_timeout, SESSION_LOAD_TIMEOUT);
    assert_eq!(options.resume_session_timeout, SESSION_RESUME_TIMEOUT);
    assert_eq!(options.delete_timeout, SESSION_DELETE_TIMEOUT);
    assert_eq!(options.stop_confirmation_timeout, STOP_CONFIRMATION_TIMEOUT);
    assert_eq!(options.cancelled_stop_wait, CANCELLED_STOP_WAIT);
}

#[test]
fn worker_report_maps_agent_capabilities_and_session_models() {
    let script = ScriptOptions {
        load_session: true,
        fork: true,
        config_options: flat_model_options("model-b", &[("model-a", "Alpha"), ("model-b", "Beta")]),
        ..ScriptOptions::default()
    };
    let (capabilities, _log) =
        run_scripted_scenario(script, AcpOptions::default(), async |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(Path::new(env!("CARGO_MANIFEST_DIR")))
                .await
                .expect("open session");
            connection.close().expect("close");
            session.capabilities
        });

    let mut expected = CapabilityReport::base();
    expected.sessions.model_switch = true;
    expected.conversations.snapshot_read = true;
    expected.conversations.fork = true;
    expected.checkpoints.agent_reads_snapshot = true;
    expected.tools.mcp_tools = true;
    assert_eq!(capabilities, expected);
}
