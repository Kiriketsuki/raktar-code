#![allow(dead_code)]

use std::path::Path;
use std::time::Duration;

use raktar_core::{
    DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult,
    RecordProviderCheck, RunReply, WORK_STYLE_NORMAL,
};
use raktar_messages::{ActivityItemRecord, Value, record_field};
use raktar_server::command_task::{
    CommandHandle, CreateThreadInput, RunCommandOutcome, ThreadCreateOutcome,
};
use raktar_server::provider_worker::ProviderWorkerConfig;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::{ActionRecord, ActionStatus, Store};

use super::common::{TempHome, WAIT_TIMEOUT};
use super::provider_worker_support::WorkerRig;

pub const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
pub const MODEL: &str = "default";

pub fn fast_config() -> ProviderWorkerConfig {
    super::provider_worker_support::fast_config()
}

pub async fn seed_ready(rig: &WorkerRig, project_id: &str, thread_id: &str) {
    seed_ready_with_model_and_mode(
        rig,
        project_id,
        thread_id,
        MODEL,
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
}

pub async fn seed_ready_with_model(
    rig: &WorkerRig,
    project_id: &str,
    thread_id: &str,
    model: &str,
) {
    seed_ready_with_model_and_mode(
        rig,
        project_id,
        thread_id,
        model,
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
}

pub async fn seed_ready_with_mode(
    rig: &WorkerRig,
    project_id: &str,
    thread_id: &str,
    permission_mode: &str,
) {
    seed_ready_with_model_and_mode(rig, project_id, thread_id, MODEL, permission_mode).await;
}

async fn seed_ready_with_model_and_mode(
    rig: &WorkerRig,
    project_id: &str,
    thread_id: &str,
    model: &str,
    permission_mode: &str,
) {
    let handle = rig.system.handle();
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: FIXED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    tokio::time::timeout(WAIT_TIMEOUT, handle.record_provider_check(input))
        .await
        .expect("provider check timeout")
        .expect("provider check");
    let root = rig.workspace.to_string_lossy().into_owned();
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_project("cmd-project", project_id, "Project", &root, false),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    assert!(
        matches!(
            reply.outcome,
            raktar_server::command_task::CommandOutcome::Accepted { .. }
        ),
        "project create must be accepted"
    );
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(thread_id),
            project_id,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model,
            permission_mode,
            work_style: WORK_STYLE_NORMAL,
        }),
    )
    .await
    .expect("thread timeout")
    .expect("thread result");
    assert!(
        matches!(reply.outcome, ThreadCreateOutcome::Accepted { .. }),
        "thread create must be accepted"
    );
}

pub async fn send_message(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
    message_id: &str,
    text: &str,
    delivery: DeliveryChoice,
) -> RunReply {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.send_message(command_id, thread_id, message_id, text, delivery),
    )
    .await
    .expect("send timeout")
    .expect("send result");
    match reply.outcome {
        RunCommandOutcome::Accepted { reply, .. } => reply,
        RunCommandOutcome::Rejected { rejection, .. } => {
            panic!("send rejected: {rejection:?}")
        }
    }
}

pub async fn send_run_id(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
    message_id: &str,
    text: &str,
    delivery: DeliveryChoice,
) -> String {
    match send_message(handle, command_id, thread_id, message_id, text, delivery).await {
        RunReply::MessageSent { run_id, .. } => run_id,
        other => panic!("expected MessageSent reply, got {other:?}"),
    }
}

pub async fn stop_thread(handle: &CommandHandle, command_id: &str, thread_id: &str) -> RunReply {
    let reply = tokio::time::timeout(WAIT_TIMEOUT, handle.stop_thread(command_id, thread_id))
        .await
        .expect("stop timeout")
        .expect("stop result");
    match reply.outcome {
        RunCommandOutcome::Accepted { reply, .. } => reply,
        RunCommandOutcome::Rejected { rejection, .. } => {
            panic!("stop rejected: {rejection:?}")
        }
    }
}

pub async fn projection_of(rig: &WorkerRig, thread_id: &str) -> Option<ThreadProjection> {
    let store = rig.system.store_handle();
    tokio::time::timeout(WAIT_TIMEOUT, thread_projection(&store, thread_id))
        .await
        .expect("projection timeout")
        .expect("projection result")
}

pub async fn wait_projection<F>(
    rig: &WorkerRig,
    thread_id: &str,
    mut predicate: F,
) -> ThreadProjection
where
    F: FnMut(&ThreadProjection) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = projection_of(rig, thread_id)
            .await
            .expect("thread projection");
        if predicate(&projection) {
            return projection;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for thread projection"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub async fn wait_run_status(
    rig: &WorkerRig,
    thread_id: &str,
    run_id: &str,
    status: &str,
) -> ThreadProjection {
    wait_projection(rig, thread_id, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == status)
    })
    .await
}

pub fn stored_actions(home: &TempHome) -> Vec<ActionRecord> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store.actions().expect("read actions")
}

pub async fn wait_action<F>(home: &TempHome, mut predicate: F) -> ActionRecord
where
    F: FnMut(&ActionRecord) -> bool,
{
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Some(row) = stored_actions(home)
            .into_iter()
            .find(|action| predicate(action))
        {
            return row;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for action"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub fn body_text<'a>(item: &'a ActivityItemRecord, name: &str) -> Option<&'a str> {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

pub fn cancelled(actions: &[ActionRecord], action_id: &str) -> bool {
    actions
        .iter()
        .any(|action| action.action_id == action_id && action.status == ActionStatus::Cancelled)
}

pub fn log_path(home: &TempHome, name: &str) -> String {
    home.path.join(name).to_string_lossy().into_owned()
}

pub fn request_log(rig: &WorkerRig, name: &str) -> String {
    log_path(&rig.home, name)
}

pub fn has_log_line(path: &str, line: &str) -> bool {
    std::fs::read_to_string(path)
        .map(|text| text.lines().any(|entry| entry == line))
        .unwrap_or(false)
}

pub fn counter_lines(path: &str) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

pub fn exists(path: &str) -> bool {
    Path::new(path).exists()
}
