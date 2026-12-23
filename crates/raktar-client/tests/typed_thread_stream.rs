//! Typed project and thread calls reach the fake agent on the thread stream. Issue #471.

mod common;

use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    CreateProjectInput, CreateThreadInput, CreateThreadMessage, LocalAgentSettingsUpdate,
    MessageDelivery, PermissionMode, ProviderStatus, SendMessageInput, StopThreadInput,
    Subscription, ThreadStreamEvent, WorkStyle,
};
use serde_json::Value;

const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const STREAM_WAIT: Duration = Duration::from_secs(15);

fn wait_agent_answer(subscription: &mut Subscription<ThreadStreamEvent>) {
    let deadline = Instant::now() + STREAM_WAIT;
    let mut saw_done = false;
    let mut run_completed = false;
    while !(saw_done && run_completed) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for the agent answer"
        );
        let event = block_on(async {
            tokio::time::timeout(remaining, subscription.next())
                .await
                .expect("thread event wait")
                .expect("thread event")
        });
        match event {
            ThreadStreamEvent::Snapshot(snapshot) => {
                let projection = &snapshot.projection;
                if projection_has_done(projection) {
                    saw_done = true;
                }
                if snapshot_completed(projection) {
                    run_completed = true;
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event {
                    let kind = event["type"].as_str();
                    if kind == Some("activity_item.changed")
                        && item_has_done(&event["payload"]["item"])
                    {
                        saw_done = true;
                    }
                    if kind == Some("run.updated") && event["payload"]["status"] == "completed" {
                        run_completed = true;
                    }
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

fn projection_has_done(projection: &Value) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(item_has_done))
}

fn snapshot_completed(projection: &Value) -> bool {
    projection["thread"]["status"] == "completed"
        || projection["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["status"] == "completed"))
}

fn item_has_done(item: &Value) -> bool {
    item["body"]["maker"] == "agent"
        && item["body"]["text"]
            .as_str()
            .is_some_and(|text| text.contains("Done."))
}

#[test]
fn project_and_thread_with_first_message_stream_the_fake_agent_answer() {
    let (server, client) = start_real_client("typed-agent-stream");
    let workspace = server.home().join("workspace");
    std::fs::create_dir_all(&workspace).expect("create workspace folder");
    let root = workspace.to_string_lossy().into_owned();
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let saved = block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments: vec![
                "--turn-script".to_string(),
                "full".to_string(),
                "--models".to_string(),
                "default=Default".to_string(),
            ],
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    assert!(saved.cursor > 0);
    wait_provider_status(&client, ProviderStatus::Ready);

    let created_project = block_on(client.create_project(
        "cmd-project",
        CreateProjectInput {
            project_id: "project-1".to_string(),
            title: "Project".to_string(),
            workspace_root: root,
            create_folder: false,
        },
    ))
    .expect("create project");
    assert_eq!(created_project.project.project_id, "project-1");

    let created_thread = block_on(client.create_thread(
        "cmd-thread",
        CreateThreadInput {
            thread_id: Some("thread-1".to_string()),
            project_id: "project-1".to_string(),
            title: "Thread".to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::NormalWork,
            first_message: Some(CreateThreadMessage {
                message_id: Some("message-1".to_string()),
                text: "Hello agent".to_string(),
            }),
        },
    ))
    .expect("create thread with first message");
    assert_eq!(created_thread.thread_id, "thread-1");
    assert!(!created_thread.repeat);
    assert!(created_thread.cursor > 0);
    let first_item = created_thread.projection["items"]
        .as_array()
        .and_then(|items| items.first())
        .expect("first message item");
    assert_eq!(first_item["item_id"], "message-1");
    assert_eq!(first_item["body"]["text"], "Hello agent");

    let stopped = block_on(client.stop_thread(
        "cmd-stop-first-run",
        StopThreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect("stop preparing first run");
    assert!(stopped.cursor > 0);
    let mut subscription = client
        .subscribe_thread("thread-1", None, false)
        .expect("subscribe thread");
    let sent = block_on(client.send_message(
        "cmd-send-message",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-2".to_string(),
            text: "Hello agent".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("send message to thread");
    assert!(sent.cursor > 0);
    wait_agent_answer(&mut subscription);
    client.shutdown().expect("shutdown");
}
