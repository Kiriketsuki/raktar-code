//! Typed edit and remove queued message calls against the real server.

mod common;

use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    ClientError, ConnectionClient, CreateProjectInput, CreateThreadInput, EditQueuedMessageInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, ProviderStatus,
    RemoveQueuedMessageInput, SendMessageInput, StopThreadInput, Subscription, ThreadStreamEvent,
    WorkStyle,
};
use raktar_wire::{ErrorReason, ErrorTag, RUN_CREATED_EVENT, RUN_UPDATED_EVENT};
use serde_json::Value;

const SERVER_LABEL: &str = "typed-queued-messages";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const RUN_WAIT: Duration = Duration::from_secs(15);
const STATUS_RUNNING: &str = "running";
const STATUS_QUEUED: &str = "queued";
const SECRET_TEXT: &str = "secret-queued-text";
const REDACTED_MARKER: &str = "[redacted]";
const REASON_RUN_NOT_QUEUED: &str = "run-not-queued";
const MISSING_THREAD_ID: &str = "missing-thread";
const MISSING_RUN_ID: &str = "missing-run";
const MESSAGE_1: &str = "message-1";
const MESSAGE_2: &str = "message-2";
const MESSAGE_3: &str = "message-3";
const CMD_EDIT_2: &str = "cmd-edit-2";
const CMD_EDIT_BLANK: &str = "cmd-edit-blank";
const CMD_EDIT_REMOVED: &str = "cmd-edit-removed";
const CMD_EDIT_MISSING_THREAD: &str = "cmd-edit-missing-thread";
const CMD_REMOVE_3: &str = "cmd-remove-3";
const CMD_REMOVE_MISSING_RUN: &str = "cmd-remove-missing-run";
const CMD_STOP: &str = "cmd-stop";

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn setup_thread(server: &common::RunningServer, client: &ConnectionClient) {
    let root = workspace_folder(server, "workspace");
    let binary = fake_agent_path().to_string_lossy().into_owned();
    block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments: vec![
                "--turn-script".to_string(),
                "wait-cancel".to_string(),
                "--models".to_string(),
                "default=Default".to_string(),
            ],
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    wait_provider_status(client, ProviderStatus::Ready);
    block_on(client.create_project(
        "cmd-project",
        CreateProjectInput {
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: root,
            create_folder: false,
        },
    ))
    .expect("create project");
    block_on(client.create_thread(
        "cmd-thread",
        CreateThreadInput {
            thread_id: Some(THREAD_ID.to_string()),
            project_id: PROJECT_ID.to_string(),
            title: "Queue".to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        },
    ))
    .expect("create thread");
}

fn send_message(
    client: &ConnectionClient,
    command_id: &str,
    message_id: &str,
    text: &str,
    delivery: MessageDelivery,
) {
    let sent = block_on(client.send_message(
        command_id,
        SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: message_id.to_string(),
            text: text.to_string(),
            delivery,
        },
    ))
    .expect("send message");
    assert!(sent.cursor > 0);
}

fn next_thread_event(
    subscription: &mut Subscription<ThreadStreamEvent>,
    deadline: Instant,
) -> ThreadStreamEvent {
    let remaining = deadline.saturating_duration_since(Instant::now());
    assert!(!remaining.is_zero(), "timed out waiting for thread event");
    block_on(async {
        tokio::time::timeout(remaining, subscription.next())
            .await
            .expect("thread event wait")
            .expect("thread event")
    })
}

fn matching_run_id(run: &Value, message_id: &str, status: &str) -> Option<String> {
    if run["user_message_id"] == message_id && run["status"] == status {
        return run["run_id"].as_str().map(str::to_string);
    }
    None
}

fn wait_run_id(
    subscription: &mut Subscription<ThreadStreamEvent>,
    message_id: &str,
    status: &str,
) -> String {
    let deadline = Instant::now() + RUN_WAIT;
    loop {
        match next_thread_event(subscription, deadline) {
            ThreadStreamEvent::Snapshot(snapshot) => {
                if let Some(run_id) = snapshot.projection["runs"].as_array().and_then(|runs| {
                    runs.iter()
                        .find_map(|run| matching_run_id(run, message_id, status))
                }) {
                    return run_id;
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && (event["type"] == RUN_CREATED_EVENT || event["type"] == RUN_UPDATED_EVENT)
                    && let Some(run_id) = matching_run_id(&event["payload"], message_id, status)
                {
                    return run_id;
                }
            }
            ThreadStreamEvent::Error(payload) => {
                panic!("thread stream error: {}", payload.message);
            }
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
            ThreadStreamEvent::Marker => {}
        }
    }
}

fn edit_input(thread_id: &str, run_id: &str, text: &str) -> EditQueuedMessageInput {
    EditQueuedMessageInput {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        text: text.to_string(),
    }
}

fn remove_input(thread_id: &str, run_id: &str) -> RemoveQueuedMessageInput {
    RemoveQueuedMessageInput {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
    }
}

fn assert_refusal(error: &ClientError, tag: ErrorTag, reason: ErrorReason) {
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, tag);
    assert_eq!(refusal.reason, Some(reason));
}

fn check_edit_calls(client: &ConnectionClient, run_id: &str) {
    let edited = block_on(client.edit_queued_message(
        CMD_EDIT_2,
        edit_input(THREAD_ID, run_id, "Edited queued text"),
    ))
    .expect("edit queued message");
    assert!(edited.cursor > 0);

    let repeated = block_on(client.edit_queued_message(
        CMD_EDIT_2,
        edit_input(THREAD_ID, run_id, "Different repeated text"),
    ))
    .expect("repeat edit queued message");
    assert_eq!(repeated.cursor, edited.cursor);

    let blank_error =
        block_on(client.edit_queued_message(CMD_EDIT_BLANK, edit_input(THREAD_ID, run_id, "   ")))
            .expect_err("blank edit text must be refused");
    assert_refusal(
        &blank_error,
        ErrorTag::InvalidRequest,
        ErrorReason::InvalidRequest,
    );
}

fn check_remove_and_refusals(client: &ConnectionClient, run_id: &str) {
    let removed =
        block_on(client.remove_queued_message(CMD_REMOVE_3, remove_input(THREAD_ID, run_id)))
            .expect("remove queued message");
    assert!(removed.cursor > 0);

    let repeated =
        block_on(client.remove_queued_message(CMD_REMOVE_3, remove_input(THREAD_ID, run_id)))
            .expect("repeat remove queued message");
    assert_eq!(repeated.cursor, removed.cursor);

    let not_queued_error = block_on(client.edit_queued_message(
        CMD_EDIT_REMOVED,
        edit_input(THREAD_ID, run_id, "After remove"),
    ))
    .expect_err("removed run must be refused");
    assert_refusal(
        &not_queued_error,
        ErrorTag::Conflict,
        ErrorReason::Other(REASON_RUN_NOT_QUEUED.to_string()),
    );

    let missing_run_error = block_on(client.remove_queued_message(
        CMD_REMOVE_MISSING_RUN,
        remove_input(THREAD_ID, MISSING_RUN_ID),
    ))
    .expect_err("unknown run must be refused");
    assert_refusal(
        &missing_run_error,
        ErrorTag::NotFound,
        ErrorReason::NotFound,
    );

    let missing_thread_error = block_on(client.edit_queued_message(
        CMD_EDIT_MISSING_THREAD,
        edit_input(MISSING_THREAD_ID, run_id, "Missing thread"),
    ))
    .expect_err("unknown thread must be refused");
    assert_refusal(
        &missing_thread_error,
        ErrorTag::NotFound,
        ErrorReason::UnknownThread,
    );
}

#[test]
fn b28_edit_input_debug_redacts_message_text() {
    let input = edit_input(THREAD_ID, "run-1", SECRET_TEXT);
    let formatted = format!("{input:?}");
    assert!(!formatted.contains(SECRET_TEXT));
    assert!(formatted.contains(REDACTED_MARKER));
}

#[test]
fn a7_a9_b28_b31_edit_and_remove_queued_messages_against_real_server() {
    let (server, client) = start_real_client(SERVER_LABEL);
    setup_thread(&server, &client);
    let mut subscription = client
        .subscribe_thread(THREAD_ID, None, false)
        .expect("subscribe thread");
    send_message(
        &client,
        "cmd-send-1",
        MESSAGE_1,
        "Wait turn",
        MessageDelivery::Automatic,
    );
    let _running_id = wait_run_id(&mut subscription, MESSAGE_1, STATUS_RUNNING);
    send_message(
        &client,
        "cmd-send-2",
        MESSAGE_2,
        "Queued two",
        MessageDelivery::Queue,
    );
    let run_2 = wait_run_id(&mut subscription, MESSAGE_2, STATUS_QUEUED);
    send_message(
        &client,
        "cmd-send-3",
        MESSAGE_3,
        "Queued three",
        MessageDelivery::Queue,
    );
    let run_3 = wait_run_id(&mut subscription, MESSAGE_3, STATUS_QUEUED);
    check_edit_calls(&client, &run_2);
    check_remove_and_refusals(&client, &run_3);
    block_on(client.stop_thread(
        CMD_STOP,
        StopThreadInput {
            thread_id: THREAD_ID.to_string(),
        },
    ))
    .expect("stop thread");
    client.shutdown().expect("shutdown");
}
