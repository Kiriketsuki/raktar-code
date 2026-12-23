mod common;
mod engine_support;

use std::time::Instant;

use engine_support::{
    FRAME_TIMEOUT, command_payload, command_response, expect_frame, fake_agent_path, open_socket,
    process_session, project_payload, send_payload, spawn_process, subscribe, thread_payload,
    wait_log_line, wait_until, workspace_folder,
};
use raktar_wire::{
    CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, PROJECT_CREATE,
    SEND_MESSAGE, STOP_THREAD,
};
use serde_json::{Value, json};

const THREAD_STREAM: &str = "thread";

fn agent_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for provider ready"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return;
        }
    }
}

fn thread_update_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == THREAD_STREAM {
        frame.payload.get("event")
    } else {
        None
    }
}

fn wait_agent_answer(client: &mut common::ws::WebSocketClient) -> String {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut saw_done = false;
    let mut run_completed = false;
    let mut first_run_id = None;
    while !(saw_done && run_completed) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the agent answer"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.name == THREAD_STREAM {
            let projection = &frame.payload["projection"];
            if let Some(run_id) = projection["runs"]
                .as_array()
                .and_then(|runs| runs.first())
                .and_then(|run| run["run_id"].as_str())
            {
                first_run_id = Some(run_id.to_string());
            }
            if projection_has_done(projection) {
                saw_done = true;
            }
            if projection_completed(projection) {
                run_completed = true;
            }
            continue;
        }
        let Some(event) = thread_update_event(&frame) else {
            continue;
        };
        if event["type"] == "run.created" {
            first_run_id = event["payload"]["run_id"].as_str().map(str::to_string);
        }
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item_has_done(item) {
                saw_done = true;
            }
        }
        if event["type"] == "run.updated" && event["payload"]["status"] == "completed" {
            run_completed = true;
        }
    }
    first_run_id.expect("first run id")
}

fn item_has_done(item: &Value) -> bool {
    item["body"]["maker"] == "agent"
        && item["body"]["text"]
            .as_str()
            .is_some_and(|text| text.contains("Done."))
}

fn projection_has_done(projection: &Value) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(item_has_done))
}

fn projection_completed(projection: &Value) -> bool {
    projection["thread"]["status"] == "completed"
        || projection["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|run| run["status"] == "completed"))
}

fn wait_error_item(client: &mut common::ws::WebSocketClient, folder: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the folder error item"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.name == THREAD_STREAM {
            if projection_has_folder_error(&frame.payload["projection"], folder) {
                return;
            }
            continue;
        }
        let Some(event) = thread_update_event(&frame) else {
            continue;
        };
        if event["type"] == "activity_item.changed"
            && item_has_folder_error(&event["payload"]["item"], folder)
        {
            return;
        }
    }
}

fn projection_has_folder_error(projection: &Value, folder: &str) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item_has_folder_error(item, folder)))
}

fn item_has_folder_error(item: &Value, folder: &str) -> bool {
    item["item_type"] == "error"
        && item["body"]["message"]
            .as_str()
            .is_some_and(|message| message.contains(folder))
}

fn wait_second_run_created(client: &mut common::ws::WebSocketClient, first_run_id: &str) -> String {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for run.created"
        );
        let frame = expect_frame(client);
        let Some(event) = thread_update_event(&frame) else {
            continue;
        };
        if event["type"] == "run.created" {
            let run_id = event["payload"]["run_id"]
                .as_str()
                .expect("run id")
                .to_string();
            if run_id != first_run_id {
                return run_id;
            }
        }
    }
}

fn wait_run_ended(client: &mut common::ws::WebSocketClient, run_id: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for run end");
        let frame = expect_frame(client);
        let Some(event) = thread_update_event(&frame) else {
            continue;
        };
        if event["type"] == "run.updated"
            && event["payload"]["run_id"] == run_id
            && matches!(
                event["payload"]["status"].as_str(),
                Some("interrupted" | "cancelled" | "completed")
            )
        {
            return;
        }
    }
}

fn wait_run_running(client: &mut common::ws::WebSocketClient, run_id: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for run running"
        );
        let frame = expect_frame(client);
        let Some(event) = thread_update_event(&frame) else {
            continue;
        };
        if event["type"] == "run.updated"
            && event["payload"]["run_id"] == run_id
            && event["payload"]["status"] == "running"
        {
            return;
        }
    }
}

#[test]
fn loopback_project_thread_message_answer_and_second_run_stop() {
    let home = common::TempHome::new("engine-loopback");
    let workspace = workspace_folder(&home);
    let request_log = home.path.join("turn-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    let env_snapshot = expect_frame(&mut env_client);
    assert_eq!(env_snapshot.kind, EnvelopeKind::Snapshot);

    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(
            &binary,
            &[
                "--turn-script",
                "full",
                "--models",
                "default=Default",
                "--request-log",
                &request_log_text,
            ],
        ),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);

    let project = command_payload(
        port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Loopback", &workspace),
    );
    assert_eq!(project["project"]["project_id"], "project-1");
    let mut first_payload = thread_payload("project-1", "thread-1", "Loopback thread");
    first_payload["first_message"] = json!({
        "text": "Hello agent",
        "message_id": "message-1",
    });
    let thread = command_payload(port, &session, "cmd-thread", CREATE_THREAD, first_payload);
    assert_eq!(thread["thread_id"], "thread-1");

    let mut client = open_socket(port, &session);
    subscribe(
        &mut client,
        "thread-sub",
        THREAD_STREAM,
        json!({"thread_id": "thread-1", "stream_text": false}),
    );
    let first_run_id = wait_agent_answer(&mut client);
    wait_log_line(&request_log_text, "session/prompt");

    let reconfigured = command_response(
        port,
        &session,
        "cmd-agent-2",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(
            &binary,
            &[
                "--turn-script",
                "wait-cancel",
                "--models",
                "default=Default",
                "--request-log",
                &request_log_text,
            ],
        ),
    );
    assert_eq!(reconfigured.status, 200);
    wait_provider_ready(&mut env_client);

    let second_thread = command_payload(
        port,
        &session,
        "cmd-thread-2",
        CREATE_THREAD,
        thread_payload("project-1", "thread-2", "Second thread"),
    );
    assert_eq!(second_thread["thread_id"], "thread-2");
    subscribe(
        &mut client,
        "thread-sub-2",
        THREAD_STREAM,
        json!({"thread_id": "thread-2", "stream_text": false}),
    );
    let second_snapshot = wait_snapshot(&mut client, "thread-sub-2");
    assert_eq!(second_snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(
        second_snapshot.payload["projection"]["thread"]["thread_id"],
        "thread-2"
    );

    let second = command_payload(
        port,
        &session,
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-2", "message-2", "Hold this turn", "automatic"),
    );
    assert!(second["cursor"].as_i64().is_some());
    let second_run_id = wait_second_run_created(&mut client, &first_run_id);
    wait_until(
        || {
            std::fs::read_to_string(&request_log)
                .map(|text| {
                    text.lines()
                        .filter(|line| *line == "session/prompt")
                        .count()
                        >= 2
                })
                .unwrap_or(false)
        },
        "second run did not reach the agent",
    );
    wait_run_running(&mut client, &second_run_id);
    let stopped = command_payload(
        port,
        &session,
        "cmd-stop",
        STOP_THREAD,
        json!({"thread_id": "thread-2"}),
    );
    assert!(stopped["cursor"].as_i64().is_some());
    wait_log_line(&request_log_text, "session/cancel");
    wait_run_ended(&mut client, &second_run_id);
    let output = process.finish();
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains("internal-error"),
            "server logged an internal error: {line}"
        );
    }
}

#[test]
fn loopback_first_message_missing_folder_shows_error_with_folder_name() {
    let home = common::TempHome::new("engine-first-missing-folder");
    let workspace = workspace_folder(&home);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    let env_snapshot = expect_frame(&mut env_client);
    assert_eq!(env_snapshot.kind, EnvelopeKind::Snapshot);
    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(
            &binary,
            &["--turn-script", "full", "--models", "default=Default"],
        ),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);
    let project = command_payload(
        port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "Missing folder", &workspace),
    );
    assert_eq!(project["project"]["project_id"], "project-1");
    std::fs::remove_dir_all(&workspace).expect("remove workspace folder");
    let mut payload = thread_payload("project-1", "thread-1", "Missing folder thread");
    payload["first_message"] = json!({
        "text": "Hello missing folder",
        "message_id": "message-1",
    });
    let thread = command_payload(port, &session, "cmd-thread", CREATE_THREAD, payload);
    assert_eq!(thread["thread_id"], "thread-1");
    let mut client = open_socket(port, &session);
    subscribe(
        &mut client,
        "thread-sub",
        THREAD_STREAM,
        json!({"thread_id": "thread-1", "stream_text": false}),
    );
    wait_error_item(&mut client, &workspace);
    let output = process.finish();
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains("internal-error"),
            "server logged an internal error: {line}"
        );
    }
}

fn wait_snapshot(client: &mut common::ws::WebSocketClient, subscription_id: &str) -> Envelope {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for snapshot {subscription_id}"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.id.as_deref() == Some(subscription_id) {
            return frame;
        }
    }
}
