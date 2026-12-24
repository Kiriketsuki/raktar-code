mod common;
mod provider_worker_support;
mod turn_support;

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{ACTIVITY_ITEM_TYPE_MESSAGE, DeliveryChoice, THREAD_STATUS_COMPLETED};

const PADDED_MESSAGE: &str = "\t  keep both ends  \n";
const TEXT_FIELD: &str = "text";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 04 A37 and B8. A message of a person keeps its white space at both ends.
async fn spec04_a37_b8_person_message_keeps_white_space_at_both_ends() {
    let rig = start_rig("turn-white-space", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(&binary, &args(&["--turn-script", "end-turn"])),
    )
    .await;
    turn_support::seed_ready(&rig, "project-1", "thread-1").await;
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        "thread-1",
        "message-1",
        PADDED_MESSAGE,
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, "thread-1", &run_id, THREAD_STATUS_COMPLETED).await;
    let message = projection
        .items
        .iter()
        .find(|item| item.item_id == "message-1")
        .expect("message item");
    assert_eq!(message.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(
        turn_support::body_text(message, TEXT_FIELD),
        Some(PADDED_MESSAGE)
    );
    stop_rig(rig).await;
}
