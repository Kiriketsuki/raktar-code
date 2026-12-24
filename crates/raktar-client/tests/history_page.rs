//! Real server thread history page proofs for Spec 02 B36, B197, E13 and E14.

mod common;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use common::{block_on, fake_agent_path, start_real_client, wait_provider_status};
use raktar_client::{
    ClientError, ClientErrorKind, ConnectionClient, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, ProviderStatus, SendMessageInput,
    ThreadStreamEvent, WorkStyle,
};
use raktar_wire::{ErrorTag, ThreadSnapshot};
use serde_json::Value;

const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const UNKNOWN_THREAD_ID: &str = "unknown-thread-id";
const INVALID_CURSOR: &str = "not-a-cursor";
const VALID_LOOKING_CURSOR: &str = "1";
const MESSAGE_COUNT: usize = 12;
const WAIT: Duration = Duration::from_secs(20);
const POLL_DELAY: Duration = Duration::from_millis(50);

fn workspace_folder(server: &common::RunningServer, name: &str) -> String {
    let folder = server.home().join(name);
    std::fs::create_dir_all(&folder).expect("create workspace folder");
    folder.to_string_lossy().into_owned()
}

fn configure_end_turn_agent(client: &ConnectionClient) {
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Local Agent".to_string()),
        executable: binary,
        arguments: vec!["--turn-script".to_string(), "end-turn".to_string()],
        environment_variables: Vec::new(),
    };
    block_on(client.update_local_agent_settings("cmd-agent", update)).expect("save local agent");
    wait_provider_status(client, ProviderStatus::Ready);
}

fn create_project_and_thread(server: &common::RunningServer, client: &ConnectionClient) {
    let root = workspace_folder(server, "workspace");
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: root,
        create_folder: false,
    };
    block_on(client.create_project("cmd-project", project)).expect("create project");
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "History proof".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    block_on(client.create_thread("cmd-thread", thread)).expect("create thread");
}

fn thread_snapshot(client: &ConnectionClient, thread_id: &str) -> ThreadSnapshot {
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
            ThreadStreamEvent::Snapshot(snapshot) => return snapshot,
            ThreadStreamEvent::Marker | ThreadStreamEvent::Update(_) => {}
            ThreadStreamEvent::Error(payload) => panic!("thread stream error: {}", payload.message),
            ThreadStreamEvent::Closed => panic!("thread stream closed"),
            ThreadStreamEvent::Failed(error) => panic!("thread stream failed: {error}"),
        }
    }
}

fn wait_for_completed_runs(client: &ConnectionClient, expected: usize) -> ThreadSnapshot {
    let deadline = Instant::now() + WAIT;
    loop {
        let snapshot = thread_snapshot(client, THREAD_ID);
        let ready = snapshot.projection["runs"].as_array().is_some_and(|runs| {
            runs.len() == expected && runs.iter().all(|run| run["status"] == "completed")
        });
        if ready {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected} completed runs"
        );
        std::thread::sleep(POLL_DELAY);
    }
}

fn send_completed_messages(client: &ConnectionClient, count: usize) -> ThreadSnapshot {
    let mut snapshot = None;
    for index in 1..=count {
        let input = SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: format!("message-{index}"),
            text: format!("Message {index}"),
            delivery: MessageDelivery::Automatic,
        };
        let command_id = format!("cmd-send-{index}");
        block_on(client.send_message(&command_id, input)).expect("send message");
        snapshot = Some(wait_for_completed_runs(client, index));
    }
    snapshot.expect("snapshot after messages")
}

fn item_ordinals(items: &[Value]) -> Vec<u64> {
    items
        .iter()
        .map(|item| item["ordinal"].as_u64().expect("item ordinal"))
        .collect()
}

fn run_ids_from_items(items: &[Value]) -> BTreeSet<String> {
    items
        .iter()
        .filter_map(|item| item["run_id"].as_str().map(str::to_string))
        .collect()
}

fn run_ids_from_runs(runs: &[Value]) -> BTreeSet<String> {
    runs.iter()
        .map(|run| run["run_id"].as_str().expect("run id").to_string())
        .collect()
}

fn assert_server_reason(error: ClientError, expected_tag: ErrorTag, expected_reason: &str) {
    let ClientErrorKind::Server(payload) = error.kind() else {
        panic!("expected server error, got {error:?}");
    };
    assert_eq!(payload.tag, expected_tag);
    assert_eq!(
        payload
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(Value::as_str),
        Some(expected_reason)
    );
}

#[test]
fn a13_b36_b197_real_server_reads_older_history_page_in_order() {
    let (server, client) = start_real_client("history-page-b36");
    configure_end_turn_agent(&client);
    create_project_and_thread(&server, &client);
    let snapshot = send_completed_messages(&client, MESSAGE_COUNT);
    assert_eq!(snapshot.has_older_items, Some(true));
    let token = snapshot
        .older_page_token
        .as_deref()
        .expect("older page token");
    let page = block_on(client.read_history_page(THREAD_ID, Some(token))).expect("history page");
    assert!(!page.items.is_empty());
    assert!(!page.has_older_items);
    assert_eq!(page.next_cursor, None);

    let snapshot_items = snapshot.projection["items"]
        .as_array()
        .expect("snapshot items");
    let snapshot_ordinals = item_ordinals(snapshot_items);
    let oldest_snapshot_ordinal = *snapshot_ordinals.iter().min().expect("snapshot ordinal");
    let page_ordinals = item_ordinals(&page.items);
    assert!(page_ordinals.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(
        page_ordinals
            .iter()
            .all(|ordinal| *ordinal < oldest_snapshot_ordinal)
    );

    let all_runs = snapshot.projection["runs"].as_array().expect("thread runs");
    let expected_runs = run_ids_from_runs(all_runs);
    let snapshot_runs = run_ids_from_items(snapshot_items);
    let page_runs = run_ids_from_items(&page.items);
    assert!(snapshot_runs.len() < expected_runs.len());
    assert!(!page_runs.is_empty());
    let combined_runs: BTreeSet<String> = snapshot_runs.union(&page_runs).cloned().collect();
    assert_eq!(combined_runs, expected_runs);
    client.shutdown().expect("shutdown");
}

#[test]
fn a13_e13_real_server_unknown_thread_returns_not_found() {
    let (_server, client) = start_real_client("history-page-e13");
    let error = block_on(client.read_history_page(UNKNOWN_THREAD_ID, Some(VALID_LOOKING_CURSOR)))
        .expect_err("unknown thread must fail");
    assert_server_reason(error, ErrorTag::NotFound, "unknown-thread");
    client.shutdown().expect("shutdown");
}

#[test]
fn a13_e14_real_server_invalid_cursor_returns_invalid_request() {
    let (server, client) = start_real_client("history-page-e14");
    configure_end_turn_agent(&client);
    create_project_and_thread(&server, &client);
    let error = block_on(client.read_history_page(THREAD_ID, Some(INVALID_CURSOR)))
        .expect_err("invalid cursor must fail");
    assert_server_reason(error, ErrorTag::InvalidRequest, "invalid-cursor");
    client.shutdown().expect("shutdown");
}
