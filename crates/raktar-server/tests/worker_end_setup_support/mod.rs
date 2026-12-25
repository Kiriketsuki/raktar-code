#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, DeliveryChoice, LOCAL_PROVIDER_ID, ProviderCheckResult,
    RecordProviderCheck,
};
use raktar_messages::ActivityItemRecord;
use raktar_server::command_task::{
    CommandHandle, CommandOutcome, CreateThreadInput, ThreadCreateOutcome,
};
use raktar_server::thread_parts::ThreadProjection;

use crate::common;
use crate::provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, save_agent,
};
use crate::turn_support;

pub const PROJECT_ID: &str = "project-1";
pub const THREAD_ID: &str = "thread-1";
pub const REQUEST_LOG_NAME: &str = "requests.txt";
pub const RUN_COUNTER_NAME: &str = "runs.txt";
pub const GATE_FILE_NAME: &str = "setup.go";
pub const GATE_CONTENT: &[u8] = b"go";
pub const MODELS_TWO: &str = "a=Alpha,b=Beta";
pub const MODEL_ALPHA: &str = "a=Alpha";
pub const MODEL_B: &str = "b";
pub const SET_CONFIG_LINE: &str = "session/set_config_option";
pub const PROMPT_LINE: &str = "session/prompt";
pub const TAG_FIELD: &str = "tag";
pub const TAG_MODEL_NOT_ADVERTISED: &str = "model-not-advertised";

const AGENT_COMMAND_ID: &str = "cmd-agent";
const MESSAGE_FIELD: &str = "message";
const WAIT_LIMIT: Duration = common::WAIT_TIMEOUT;

pub async fn save_setup_agent(rig: &WorkerRig, flags: &[&str]) {
    save_agent(
        rig,
        AGENT_COMMAND_ID,
        agent_settings(&fake_agent_path(), &args(flags)),
    )
    .await;
}

pub async fn send_turn(handle: &CommandHandle, suffix: &str, text: &str) -> String {
    turn_support::send_run_id(
        handle,
        &format!("cmd-send-{suffix}"),
        THREAD_ID,
        &format!("message-{suffix}"),
        text,
        DeliveryChoice::Automatic,
    )
    .await
}

pub async fn set_permission_mode(handle: &CommandHandle, command_id: &str, mode: &str) {
    let reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.set_thread_permission_mode(command_id, THREAD_ID, mode),
    )
    .await
    .expect("permission mode timeout")
    .expect("permission mode result");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
}

pub async fn seed_ready_with_options(
    rig: &WorkerRig,
    model: &str,
    permission_mode: &str,
    work_style: &str,
) {
    let handle = rig.system.handle();
    record_ready_provider(&handle).await;
    let root = path_string(&rig.workspace);
    let project_reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.create_project("cmd-project", PROJECT_ID, "Project", &root, false),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    assert!(matches!(
        project_reply.outcome,
        CommandOutcome::Accepted { .. }
    ));
    let thread_reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model,
            permission_mode,
            work_style,
        }),
    )
    .await
    .expect("thread timeout")
    .expect("thread result");
    assert!(matches!(
        thread_reply.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

async fn record_ready_provider(handle: &CommandHandle) {
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: turn_support::FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: turn_support::FIXED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    tokio::time::timeout(WAIT_LIMIT, handle.record_provider_check(input))
        .await
        .expect("provider check timeout")
        .expect("provider check");
}

pub fn find_error_item<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
        })
        .expect("error item")
}

pub fn assert_model_error_message(error: &ActivityItemRecord, model: &str) {
    let message = turn_support::body_text(error, MESSAGE_FIELD).expect("error message");
    let expected = format!("The agent does not offer model {model}. Choose another model.");
    assert_eq!(message, expected);
}

pub fn assert_started_thread_model_error_message(error: &ActivityItemRecord, model: &str) {
    let message = turn_support::body_text(error, MESSAGE_FIELD).expect("error message");
    let expected = format!(
        "The agent does not offer model {model}. Start a new thread with another model, or set the agent that offers this model."
    );
    assert_eq!(message, expected);
}

pub fn count_log_line(path: &str, line: &str) -> usize {
    let path_ref = PathBuf::from(path);
    fs::read_to_string(path_ref)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

pub fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
