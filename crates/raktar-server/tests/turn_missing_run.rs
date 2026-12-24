mod common;
mod provider_worker_support;
mod turn_support;

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    turn_request,
};
use raktar_messages::{PermissionMode, TurnStartReply, WorkStyle};
use raktar_store::EventFilter;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turn_start_without_a_run_fails_conversation_record_before_prompt() {
    let rig = start_rig("engine-missing-run", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "missing-run-requests.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "wait-cancel",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-1",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let reply = rig.workers.start_turn(request).await;
    match reply {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "conversation-record-failed"),
        other => panic!("conversation record commit must fail: {other:?}"),
    }
    assert!(!turn_support::has_log_line(&request_log, "session/prompt"));
    assert!(!turn_support::has_log_line(&request_log, "session/cancel"));
    let stored = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("stored events");
    assert!(
        stored.iter().all(|event| {
            event.event_type != "activity_item.changed"
                && event.event_type != "run.created"
                && event.event_type != "thread.conversation_opened"
        }),
        "no conversation record or activity may be stored for a missing run"
    );
    stop_rig(rig).await;
}
