//! Workspace ready step for a thread created with a first message. Issue #492.

mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{fast_config, start_rig, stop_rig};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_CANCELLED,
    ATTEMPT_STATUS_FAILED, ATTEMPT_STATUS_INTERRUPTED, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RESTART_NOTICE_TEXT, RecordProviderCheck,
    START_TURN_ACTION_KIND, THREAD_STATUS_CANCELLED, THREAD_STATUS_FAILED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_PREPARING, THREAD_STATUS_STARTING, WORK_STYLE_NORMAL,
};
use raktar_server::command_task::{
    CommandError, CommandHandle, CommandPayload, CommandReply, CommandRequest, CommandSystem,
    FirstMessageInput, RunCommandOutcome,
};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::{Store, TargetKind};
use raktar_wire::CREATE_THREAD;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MESSAGE_ID: &str = "message-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const WORKSPACE_FOLDER: &str = "workspace";
const WORKSPACE_READY_COMMAND_NAME: &str = "workspace.ready";
const FAIL_TRIGGER_NAME: &str = "fail_workspace_ready";
const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const TEXT_FIELD: &str = "text";

struct Case {
    home: TempHome,
    workspace: PathBuf,
    identity: String,
}

impl Case {
    fn new(name: &str) -> Self {
        let home = TempHome::new(name);
        let workspace = home.path.join(WORKSPACE_FOLDER);
        fs::create_dir_all(&workspace).expect("create workspace");
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        Self {
            home,
            workspace,
            identity,
        }
    }
}

fn start_system(case: &Case) -> CommandSystem {
    let store = Store::open(state_home::database_path(&case.home.path)).expect("open store");
    CommandSystem::start_with_follow_up(store, case.identity.clone(), FollowUpConfig::default())
        .expect("start system")
}

async fn seed_project(system: &CommandSystem, case: &Case) {
    let handle = system.handle();
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: String::new(),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("provider check");
    let root = case.workspace.to_string_lossy().into_owned();
    handle
        .create_project("cmd-project", PROJECT_ID, "Project", &root, false)
        .await
        .expect("create project");
}

fn first_message_request(command_id: &str, thread_id: &str, message_id: &str) -> CommandRequest {
    CommandRequest {
        command_id: command_id.to_string(),
        command_name: CREATE_THREAD.to_string(),
        target_kind: TargetKind::Thread,
        target: thread_id.to_string(),
        payload: CommandPayload::CreateThread {
            project_id: PROJECT_ID.to_string(),
            title: "Thread".to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "default".to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
            first_message: Some(FirstMessageInput {
                message_id: Some(message_id.to_string()),
                text: "Hello".to_string(),
            }),
        },
    }
}

async fn submit(
    handle: &CommandHandle,
    request: CommandRequest,
) -> Result<CommandReply, CommandError> {
    tokio::time::timeout(WAIT_TIMEOUT, handle.submit(request))
        .await
        .expect("command timeout")
}

fn test_connection(case: &Case) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(state_home::database_path(&case.home.path))
        .expect("open test connection");
    connection
        .busy_timeout(Duration::from_secs(5))
        .expect("busy timeout");
    connection
}

fn install_fail_trigger(case: &Case) {
    let connection = test_connection(case);
    let sql = format!(
        "CREATE TRIGGER {FAIL_TRIGGER_NAME} BEFORE INSERT ON command_records \
         WHEN NEW.command_name = '{WORKSPACE_READY_COMMAND_NAME}' \
         BEGIN SELECT RAISE(ABORT, 'workspace ready commit failed'); END;"
    );
    connection
        .execute_batch(&sql)
        .expect("install failing trigger");
}

fn remove_fail_trigger(case: &Case) {
    let connection = test_connection(case);
    let sql = format!("DROP TRIGGER IF EXISTS {FAIL_TRIGGER_NAME};");
    connection
        .execute_batch(&sql)
        .expect("remove failing trigger");
}

async fn projection_of(system: &CommandSystem, thread_id: &str) -> ThreadProjection {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        thread_projection(&system.store_handle(), thread_id),
    )
    .await
    .expect("projection timeout")
    .expect("projection result")
    .expect("thread exists")
}

fn stored_action_kinds(case: &Case) -> Vec<String> {
    let store = Store::open(state_home::database_path(&case.home.path)).expect("read store");
    store
        .actions()
        .expect("read actions")
        .into_iter()
        .map(|action| action.kind)
        .collect()
}

fn has_turn_start_action(case: &Case) -> bool {
    stored_action_kinds(case)
        .into_iter()
        .any(|kind| kind == START_TURN_ACTION_KIND)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_commit_failure_retries_workspace_ready_on_repeat() {
    let case = Case::new("first-message-second-failure");
    let mut system = start_system(&case);
    seed_project(&system, &case).await;
    install_fail_trigger(&case);
    let request = first_message_request("cmd-first", THREAD_ID, MESSAGE_ID);
    let error = submit(&system.handle(), request.clone())
        .await
        .expect_err("workspace ready commit must fail");
    assert!(
        matches!(error, CommandError::Conflict | CommandError::Store(_)),
        "unexpected error: {error:?}"
    );
    let before = projection_of(&system, THREAD_ID).await;
    assert_eq!(before.runs[0].status, THREAD_STATUS_PREPARING);
    assert!(!has_turn_start_action(&case));
    remove_fail_trigger(&case);
    let reply = submit(&system.handle(), request)
        .await
        .expect("repeat must run the workspace ready step again");
    assert!(reply.repeat);
    let after = projection_of(&system, THREAD_ID).await;
    assert_eq!(after.runs[0].status, THREAD_STATUS_STARTING);
    assert_eq!(after.thread.status, THREAD_STATUS_STARTING);
    assert!(has_turn_start_action(&case));
    let state = tokio::time::timeout(WAIT_TIMEOUT, system.handle().decision_state())
        .await
        .expect("state timeout")
        .expect("decision state");
    assert_eq!(
        state.run(&after.runs[0].run_id).expect("run").status,
        THREAD_STATUS_STARTING
    );
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_STARTING
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_between_steps_ends_the_run_and_starts_no_turn() {
    let case = Case::new("first-message-stop-between");
    let mut system = start_system(&case);
    seed_project(&system, &case).await;
    install_fail_trigger(&case);
    let request = first_message_request("cmd-first", THREAD_ID, MESSAGE_ID);
    submit(&system.handle(), request.clone())
        .await
        .expect_err("workspace ready commit must fail");
    let stopped = tokio::time::timeout(
        WAIT_TIMEOUT,
        system.handle().stop_thread("cmd-stop", THREAD_ID),
    )
    .await
    .expect("stop timeout")
    .expect("stop accepted");
    assert!(matches!(
        stopped.outcome,
        RunCommandOutcome::Accepted { .. }
    ));
    remove_fail_trigger(&case);
    let reply = submit(&system.handle(), request)
        .await
        .expect("repeat accepted stored reply");
    assert!(reply.repeat);
    let projection = projection_of(&system, THREAD_ID).await;
    assert_eq!(projection.runs[0].status, THREAD_STATUS_INTERRUPTED);
    assert_eq!(projection.thread.status, THREAD_STATUS_INTERRUPTED);
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == projection.runs[0].run_id)
        .expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    assert!(!has_turn_start_action(&case));
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_between_steps_recovers_preparing_run_with_notice() {
    let case = Case::new("first-message-restart-gap");
    {
        let mut system = start_system(&case);
        seed_project(&system, &case).await;
        install_fail_trigger(&case);
        let request = first_message_request("cmd-first", THREAD_ID, MESSAGE_ID);
        submit(&system.handle(), request)
            .await
            .expect_err("workspace ready commit must fail");
        let before = projection_of(&system, THREAD_ID).await;
        assert_eq!(before.runs[0].status, THREAD_STATUS_PREPARING);
        system.shutdown().await;
    }
    remove_fail_trigger(&case);
    let mut restarted = start_system(&case);
    let projection = projection_of(&restarted, THREAD_ID).await;
    let run = &projection.runs[0];
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert!(run.completed_at.is_some());
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run.run_id)
        .expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    let notices: Vec<_> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(run.run_id.as_str())
                && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
        })
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        turn_support::body_text(notices[0], TEXT_FIELD),
        Some(RESTART_NOTICE_TEXT)
    );
    assert!(!has_turn_start_action(&case));
    restarted.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_folder_on_first_message_shows_error_item_with_folder_name() {
    let rig = start_rig("first-message-missing-folder", fast_config()).await;
    turn_support::seed_ready(&rig, PROJECT_ID, "thread-existing").await;
    let folder = rig.workspace.to_string_lossy().into_owned();
    fs::remove_dir_all(&rig.workspace).expect("remove workspace");
    let request = first_message_request("cmd-first", THREAD_ID, MESSAGE_ID);
    tokio::time::timeout(WAIT_TIMEOUT, rig.system.handle().submit(request))
        .await
        .expect("submit timeout")
        .expect("first message create accepted");
    let projection = turn_support::wait_projection(&rig, THREAD_ID, |projection| {
        projection
            .runs
            .iter()
            .any(|run| run.status == THREAD_STATUS_FAILED)
    })
    .await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.thread_id == THREAD_ID)
        .expect("first message run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run.run_id)
        .expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_FAILED);
    assert_eq!(projection.thread.status, THREAD_STATUS_FAILED);
    let error = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR
                && item.run_id.as_deref() == Some(run.run_id.as_str())
        })
        .expect("missing folder error item");
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some("invalid-folder")
    );
    let message = turn_support::body_text(error, MESSAGE_FIELD).expect("error message");
    assert!(message.contains(&folder));
    stop_rig(rig).await;
}
