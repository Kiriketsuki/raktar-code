mod common;
mod provider_worker_support;
mod turn_support;

use std::time::Duration;

use common::TempHome;
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_NOTICE, DeliveryChoice, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, thread_stream,
};
use raktar_server::command_task::{CommandOutcome, CommandSystem};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RECORD_KIND: &str = "thread_conversation";
const CONVERSATION_COMMAND_NAME: &str = "thread.conversation_opened";
const FAIL_TRIGGER_NAME: &str = "fail_conversation_record";

fn conversation_record(home: &TempHome) -> Option<String> {
    let store = Store::open(state_home::database_path(&home.path)).expect("read store");
    store
        .read_model_row(RECORD_KIND, THREAD_ID)
        .expect("read conversation record")
}

fn conversation_event_count(home: &TempHome) -> usize {
    let store = Store::open(state_home::database_path(&home.path)).expect("read store");
    store
        .read_events(&EventFilter {
            stream: Some(thread_stream(THREAD_ID)),
            event_type: Some(CONVERSATION_COMMAND_NAME.to_string()),
            ..EventFilter::default()
        })
        .expect("read events")
        .len()
}

fn test_connection(home: &TempHome) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(state_home::database_path(&home.path))
        .expect("open test connection");
    connection
        .busy_timeout(Duration::from_secs(5))
        .expect("busy timeout");
    connection
}

fn install_fail_trigger(home: &TempHome) {
    let connection = test_connection(home);
    let sql = format!(
        "CREATE TRIGGER {FAIL_TRIGGER_NAME} BEFORE INSERT ON command_records \
         WHEN NEW.command_name = '{CONVERSATION_COMMAND_NAME}' \
         BEGIN SELECT RAISE(ABORT, 'conversation record commit failed'); END;"
    );
    connection
        .execute_batch(&sql)
        .expect("install failing trigger");
}

fn remove_fail_trigger(home: &TempHome) {
    let connection = test_connection(home);
    connection
        .execute_batch(&format!("DROP TRIGGER IF EXISTS {FAIL_TRIGGER_NAME};"))
        .expect("remove failing trigger");
}

async fn restart_rig(rig: WorkerRig) -> WorkerRig {
    let WorkerRig {
        home,
        mut system,
        workers,
        workspace,
    } = rig;
    drop(workers);
    system.shutdown().await;
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
            .expect("restart system");
    let workers = system.start_provider_workers(fast_config());
    WorkerRig {
        home,
        system,
        workers,
        workspace,
    }
}

fn log_count(path: &str, line: &str) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_commit_of_native_id_fails_turn_with_error_item_and_no_prompt() {
    let rig = start_rig("conversation-commit-failure", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = turn_support::request_log(&rig, "requests-failed-commit.txt");
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    assert_eq!(conversation_record(&rig.home), None);
    install_fail_trigger(&rig.home);
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_FAILED).await;
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("attempt");
    assert_eq!(attempt.status, THREAD_STATUS_FAILED);
    let error = projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR
                && item.run_id.as_deref() == Some(run_id.as_str())
        })
        .expect("failed start error item");
    assert!(
        turn_support::body_text(error, "tag").is_some_and(|tag| !tag.is_empty()),
        "the failed start error item has a tag"
    );
    assert_eq!(conversation_record(&rig.home), None);
    assert_eq!(log_count(&request_log, "session/new"), 1);
    assert_eq!(log_count(&request_log, "session/prompt"), 0);
    remove_fail_trigger(&rig.home);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_new_conversation_after_failed_load_keeps_the_old_id() {
    let rig = start_rig("conversation-load-new-failure", fast_config()).await;
    let binary = fake_agent_path();
    let request_log = rig
        .home
        .path
        .join("requests-load-new-failure.txt")
        .to_string_lossy()
        .into_owned();
    save_agent(
        &rig,
        "cmd-agent-1",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                "old-session",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let first_run = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "First message",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_COMPLETED).await;
    assert!(
        conversation_record(&rig.home)
            .expect("conversation record")
            .contains("old-session")
    );
    let rig = restart_rig(rig).await;
    save_agent(
        &rig,
        "cmd-agent-2",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--fail-load",
                "--fail-session",
                "--session-id",
                "new-session",
                "--request-log",
                &request_log,
            ]),
        ),
    )
    .await;
    let second_run = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-2",
        THREAD_ID,
        "message-2",
        "Second message",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    assert!(projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_ERROR
            && item.run_id.as_deref() == Some(second_run.as_str())
    }));
    assert!(
        !projection
            .items
            .iter()
            .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE),
        "no lost conversation notice when session/new fails"
    );
    let record = conversation_record(&rig.home).expect("old conversation record");
    assert!(record.contains("old-session"));
    assert!(!record.contains("new-session"));
    assert_eq!(log_count(&request_log, "session/load id=old-session"), 1);
    assert_eq!(log_count(&request_log, "session/prompt"), 1);

    let third_run = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-3",
        THREAD_ID,
        "message-3",
        "Third message",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &third_run, THREAD_STATUS_FAILED).await;
    assert!(
        !projection
            .items
            .iter()
            .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE),
        "no lost conversation notice when session/new fails"
    );
    assert_eq!(log_count(&request_log, "session/load id=old-session"), 2);
    assert_eq!(log_count(&request_log, "session/prompt"), 1);
    assert!(
        conversation_record(&rig.home)
            .expect("old conversation record")
            .contains("old-session")
    );
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_conversation_records_one_event_and_record_and_delete_removes_it() {
    let rig = start_rig("conversation-record-delete", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-agent",
        agent_settings(
            &binary,
            &args(&["--turn-script", "end-turn", "--load-session"]),
        ),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    assert_eq!(conversation_record(&rig.home), None);
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert!(
        conversation_record(&rig.home)
            .expect("conversation record")
            .contains("scripted-session")
    );
    assert_eq!(conversation_event_count(&rig.home), 1);
    let deleted = rig
        .system
        .handle()
        .delete_thread("cmd-delete", THREAD_ID)
        .await
        .expect("delete thread");
    assert!(matches!(deleted.outcome, CommandOutcome::Accepted { .. }));
    assert_eq!(conversation_record(&rig.home), None);
    stop_rig(rig).await;
}
