//! Typed visit and mark unread calls against the real server on loopback.

mod common;

use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    CreateProjectInput, CreateThreadInput, LocalAgentSettingsUpdate, MarkThreadUnreadInput,
    MessageDelivery, PermissionMode, ProviderStatus, SendMessageInput, Subscription,
    ThreadStreamEvent, VisitThreadInput, WorkStyle,
};
use raktar_wire::{ErrorReason, ErrorTag};

const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const RUN_WAIT: Duration = Duration::from_secs(15);
const VISIT_TIME: &str = "2030-01-01T00:00:00Z";

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn wait_run_completed(subscription: &mut Subscription<ThreadStreamEvent>) {
    let deadline = Instant::now() + RUN_WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for the completed run"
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
                let completed = projection["thread"]["status"] == "completed"
                    || projection["runs"]
                        .as_array()
                        .is_some_and(|runs| runs.iter().any(|run| run["status"] == "completed"));
                if completed {
                    return;
                }
            }
            ThreadStreamEvent::Update(update) => {
                if let Some(event) = &update.event
                    && event["type"] == "run.updated"
                    && event["payload"]["status"] == "completed"
                {
                    return;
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

#[test]
fn visit_and_mark_unread_calls_work_and_map_refusals() {
    let (server, client) = start_real_client("typed-visits");
    let root = workspace_folder(&server, "workspace");
    let binary = fake_agent_path().to_string_lossy().into_owned();
    block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments: vec![
                "--turn-script".to_string(),
                "end-turn".to_string(),
                "--models".to_string(),
                "default=Default".to_string(),
            ],
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    wait_provider_status(&client, ProviderStatus::Ready);
    block_on(client.create_project(
        "cmd-project",
        CreateProjectInput {
            project_id: "project-1".to_string(),
            title: "Project".to_string(),
            workspace_root: root,
            create_folder: false,
        },
    ))
    .expect("create project");
    block_on(client.create_thread(
        "cmd-thread",
        CreateThreadInput {
            thread_id: Some("thread-1".to_string()),
            project_id: "project-1".to_string(),
            title: "Thread".to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::NormalWork,
            first_message: None,
        },
    ))
    .expect("create thread");

    let visited = block_on(client.visit_thread(
        "cmd-visit",
        VisitThreadInput {
            thread_id: "thread-1".to_string(),
            visit_time: VISIT_TIME.to_string(),
        },
    ))
    .expect("visit thread");
    assert!(visited.cursor > 0);

    let unread_error = block_on(client.mark_thread_unread(
        "cmd-unread-idle",
        MarkThreadUnreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect_err("idle thread cannot be marked unread");
    let refusal = unread_error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::InvalidRequest);
    assert_eq!(refusal.reason, Some(ErrorReason::InvalidRequest));

    let mut subscription = client
        .subscribe_thread("thread-1", None, false)
        .expect("subscribe thread");
    let sent = block_on(client.send_message(
        "cmd-send",
        SendMessageInput {
            thread_id: "thread-1".to_string(),
            message_id: "message-1".to_string(),
            text: "Hello agent".to_string(),
            delivery: MessageDelivery::Automatic,
        },
    ))
    .expect("send message");
    assert!(sent.cursor > 0);
    wait_run_completed(&mut subscription);

    let unread = block_on(client.mark_thread_unread(
        "cmd-unread",
        MarkThreadUnreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect("mark thread unread");
    assert!(unread.cursor > 0);

    let visit_error = block_on(client.visit_thread(
        "cmd-visit-bad",
        VisitThreadInput {
            thread_id: "thread-1".to_string(),
            visit_time: "not-a-time".to_string(),
        },
    ))
    .expect_err("invalid visit time must be refused");
    let refusal = visit_error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::InvalidRequest);
    assert_eq!(refusal.reason, Some(ErrorReason::InvalidRequest));
    client.shutdown().expect("shutdown");
}
