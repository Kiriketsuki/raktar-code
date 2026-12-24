//! Real server stop and Emergency stop proof with the scripted agent.

mod common;

use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    ConnectionClient, CreateProjectInput, CreateThreadInput, EmergencyStopInput,
    EmergencyStopOutcome, LocalAgentSettingsUpdate, MessageDelivery, PermissionMode,
    ProviderStatus, SendMessageInput, StopThreadInput, ThreadStreamEvent, WorkStyle,
};
use serde_json::Value;

const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const WAIT: Duration = Duration::from_secs(15);

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn configure_agent(client: &ConnectionClient, arguments: Vec<String>) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    block_on(client.update_local_agent_settings(
        "cmd-agent",
        LocalAgentSettingsUpdate {
            enabled: true,
            display_name: Some("Local Agent".to_string()),
            executable: binary,
            arguments,
            environment_variables: Vec::new(),
        },
    ))
    .expect("save local agent");
    wait_provider_status(client, ProviderStatus::Ready);
}

fn create_project(client: &ConnectionClient, root: &str) {
    let input = CreateProjectInput {
        project_id: "project-1".to_string(),
        title: "Project".to_string(),
        workspace_root: root.to_string(),
        create_folder: false,
    };
    block_on(client.create_project("cmd-project", input)).expect("create project");
}

fn create_thread(client: &ConnectionClient) {
    let input = CreateThreadInput {
        thread_id: Some("thread-1".to_string()),
        project_id: "project-1".to_string(),
        title: "Stop proof".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    block_on(client.create_thread("cmd-thread", input)).expect("create thread");
}

fn send_wait(client: &ConnectionClient) {
    let input = SendMessageInput {
        thread_id: "thread-1".to_string(),
        message_id: "message-1".to_string(),
        text: "wait".to_string(),
        delivery: MessageDelivery::Automatic,
    };
    block_on(client.send_message("cmd-send", input)).expect("send message");
}

fn thread_projection(client: &ConnectionClient, thread_id: &str) -> Value {
    let mut subscription = client
        .subscribe_thread(thread_id, None, false)
        .expect("subscribe thread");
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for snapshot");
        let event = block_on(async {
            tokio::time::timeout(remaining, subscription.next())
                .await
                .expect("thread event wait")
                .expect("thread event")
        });
        match event {
            ThreadStreamEvent::Snapshot(snapshot) => return snapshot.projection,
            ThreadStreamEvent::Marker | ThreadStreamEvent::Update(_) => {}
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
        }
    }
}

fn wait_thread_projection<F>(
    client: &ConnectionClient,
    thread_id: &str,
    timeout: Duration,
    mut predicate: F,
) -> Value
where
    F: FnMut(&Value) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        let projection = thread_projection(client, thread_id);
        if predicate(&projection) {
            return projection;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for thread projection"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn run_record<'a>(projection: &'a Value, run_id: &str) -> &'a Value {
    projection["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["run_id"] == run_id))
        .expect("run record")
}

fn running_run_id(projection: &Value) -> String {
    projection["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["status"] == "running"))
        .and_then(|run| run["run_id"].as_str())
        .expect("running run id")
        .to_string()
}

fn start_running_run(server: &common::RunningServer, client: &ConnectionClient) -> String {
    let root = workspace_folder(server, "workspace");
    create_project(client, &root);
    create_thread(client);
    send_wait(client);
    let running = wait_thread_projection(client, "thread-1", WAIT, |projection| {
        projection["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["status"] == "running"))
    });
    running_run_id(&running)
}

#[test]
fn s7_real_stop_with_wait_agent_records_stop_time_and_ends_run() {
    let (server, client) = start_real_client("real-stop");
    configure_agent(
        &client,
        vec!["--turn-script".to_string(), "wait-cancel".to_string()],
    );
    let run_id = start_running_run(&server, &client);
    block_on(client.stop_thread(
        "cmd-stop",
        StopThreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect("stop thread");
    let stopped = wait_thread_projection(&client, "thread-1", WAIT, |projection| {
        run_record(projection, &run_id)["status"] == "interrupted"
    });
    let run = run_record(&stopped, &run_id);
    assert_eq!(run["status"], "interrupted");
    assert!(run["stop_requested_at"].is_string());
    assert_eq!(stopped["thread"]["status"], "interrupted");
    client.shutdown().expect("shutdown");
}

#[test]
fn s7_real_emergency_stop_with_silent_agent_ends_run() {
    let (server, client) = start_real_client("real-emergency");
    configure_agent(
        &client,
        vec![
            "--turn-script".to_string(),
            "wait-cancel".to_string(),
            "--ignore-cancel".to_string(),
        ],
    );
    let run_id = start_running_run(&server, &client);
    block_on(client.stop_thread(
        "cmd-stop",
        StopThreadInput {
            thread_id: "thread-1".to_string(),
        },
    ))
    .expect("stop thread");
    let still_running = wait_thread_projection(&client, "thread-1", WAIT, |projection| {
        let run = run_record(projection, &run_id);
        run["status"] == "running" && run["stop_requested_at"].is_string()
    });
    assert_eq!(run_record(&still_running, &run_id)["status"], "running");
    let reply = block_on(async {
        tokio::time::timeout(
            Duration::from_secs(30),
            client.emergency_stop(
                "cmd-emergency",
                EmergencyStopInput {
                    thread_id: "thread-1".to_string(),
                    run_id: Some(run_id.clone()),
                },
            ),
        )
        .await
        .expect("emergency stop timeout")
    })
    .expect("emergency stop");
    assert!(matches!(
        reply.outcome,
        EmergencyStopOutcome::Released
            | EmergencyStopOutcome::Releasing
            | EmergencyStopOutcome::Killed
    ));
    let ended = wait_thread_projection(&client, "thread-1", Duration::from_secs(30), |p| {
        run_record(p, &run_id)["status"] == "interrupted"
    });
    assert_eq!(run_record(&ended, &run_id)["status"], "interrupted");
    assert_eq!(ended["thread"]["status"], "interrupted");
    client.shutdown().expect("shutdown");
}

#[test]
fn b47_real_failed_run_with_scripted_agent_reads_reason_in_live_thread() {
    let (server, client) = start_real_client("real-failure");
    configure_agent(
        &client,
        vec![
            "--turn-script".to_string(),
            "prompt-error".to_string(),
            "--prompt-error-message".to_string(),
            "scripted failure reason".to_string(),
        ],
    );
    let root = workspace_folder(&server, "workspace");
    create_project(&client, &root);
    create_thread(&client);
    send_wait(&client);
    let failed = wait_thread_projection(&client, "thread-1", WAIT, |projection| {
        projection["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["status"] == "failed"))
            && projection["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item["type"] == "error"))
    });
    let item = failed["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["type"] == "error"))
        .expect("error item");
    assert_eq!(item["body"]["tag"], "prompt-error");
    assert_eq!(item["body"]["message"], "scripted failure reason");
    assert_eq!(failed["thread"]["status"], "failed");
    client.shutdown().expect("shutdown");
}
