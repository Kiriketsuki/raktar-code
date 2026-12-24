use raktar_messages::ActivityItemRecord;
use raktar_server::command_task::{CommandHandle, CommandOutcome};
use raktar_server::thread_parts::ThreadProjection;

use super::common;
use super::provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, save_agent,
};

pub(crate) const PROJECT_ID: &str = "project-1";
pub(crate) const THREAD_ID: &str = "thread-1";
pub(crate) const MESSAGE_1_ID: &str = "message-1";
pub(crate) const MESSAGE_STEER_ID: &str = "message-steer-1";
pub(crate) const SECOND_ATTEMPT_ORDINAL: u64 = 2;

pub(crate) async fn save_fake_agent(rig: &WorkerRig, flags: &[&str]) {
    let binary = fake_agent_path();
    save_agent(rig, "cmd-agent", agent_settings(&binary, &args(flags))).await;
}

pub(crate) async fn set_permission_mode_accepted(
    handle: &CommandHandle,
    command_id: &str,
    mode: &str,
) {
    let reply = tokio::time::timeout(
        common::WAIT_TIMEOUT,
        handle.set_thread_permission_mode(command_id, THREAD_ID, mode),
    )
    .await
    .expect("permission mode timeout")
    .expect("permission mode result");
    assert!(
        matches!(reply.outcome, CommandOutcome::Accepted { .. }),
        "permission mode change must be accepted: {reply:?}"
    );
}

pub(crate) fn find_item<'a>(
    projection: &'a ThreadProjection,
    item_id: &str,
) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| item.item_id == item_id)
        .expect("activity item")
}
