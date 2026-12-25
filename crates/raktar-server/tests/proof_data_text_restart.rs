mod common;
mod conversation_support;
mod engine_support;

use std::time::{Duration, Instant};

use common::TempHome;
use common::process::{kill_matching_process, wait_process_gone};
use common::ws::WebSocketClient;
use conversation_support::{
    RunningServer, THREAD_ID, THREAD_STREAM, thread_projection, wait_thread_snapshot,
};
use engine_support::{
    FRAME_TIMEOUT, command_payload, expect_frame, fake_agent_path, open_socket_with_pass,
    send_payload, subscribe, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_RUNNING,
    ACTIVITY_ITEM_TYPE_MESSAGE, TEXT_STEP_INTERVAL_MS, read_activity_item_record,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, FromValue, Value, from_text, record_field,
};
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{Envelope, EnvelopeKind, SEND_MESSAGE};
use serde_json::{Value as JsonValue, json};

const AGENT_COMMAND_ID: &str = "cmd-agent-stream-restart";
const SEND_COMMAND_ID: &str = "cmd-send-stream-restart";
const USER_MESSAGE_ID: &str = "message-1";
const THREAD_SUB_ID: &str = "thread-sub";
const TEXT_FIELD: &str = "text";
const USER_PROMPT: &str = "Stream two blocks";
const DELIVERY_AUTOMATIC: &str = "automatic";
const SECOND_FLAG_FILE: &str = "send-second.flag";
const END_FLAG_FILE: &str = "send-end.flag";
const AGENT_PID_FILE: &str = "agent.pid";
const FLAG_MARKER_BYTES: &[u8] = b"go";
const STREAM_TWO_FIRST_BLOCK: &str = "First block.\n\n";
const STREAM_TWO_COMMITTED: &str = "First block.\n\nSecond block.\n\n";
const HELD_TAIL: &str = "Tail";
const SINGLE_ITEM_COUNT: usize = 1;
const STEP_INTERVAL_MARGIN_MS: u64 = 50;
const AGENT_GONE_WAIT: Duration = Duration::from_secs(15);

struct ProcessCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_file: String,
    armed: bool,
}

impl ProcessCleanupGuard {
    fn new(home: &TempHome, pid_file: String) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let home_marker = home.path.to_string_lossy().into_owned();
        Self {
            program_name,
            home_marker,
            pid_file,
            armed: true,
        }
    }

    fn kill_and_wait(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        if let Some(pid) = read_pid_if_present(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
            assert!(
                wait_process_gone(pid, AGENT_GONE_WAIT),
                "fake agent process {pid} stayed alive after server kill"
            );
        }
    }
}

impl Drop for ProcessCleanupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(pid) = read_pid_if_present(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
            let _gone = wait_process_gone(pid, AGENT_GONE_WAIT);
        }
    }
}

struct BlockMatch {
    run_id: String,
    item_id: String,
}

fn read_pid_if_present(path: &str) -> Option<u32> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text.trim().parse::<u32>().expect("parse agent pid")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("read agent pid file failed: {error}"),
    }
}

fn open_thread_client(server: &RunningServer) -> WebSocketClient {
    let (mut client, pass) = open_socket_with_pass(server.port, &server.session);
    server.process.register_secret(&pass);
    subscribe(
        &mut client,
        THREAD_SUB_ID,
        THREAD_STREAM,
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    let _snapshot = wait_thread_snapshot(&mut client);
    client
}

fn thread_update_event(frame: &Envelope) -> Option<&JsonValue> {
    if frame.kind == EnvelopeKind::Update && frame.name == THREAD_STREAM {
        frame.payload.get("event")
    } else {
        None
    }
}

fn matching_running_block(
    frame: &Envelope,
    expected_item_id: Option<&str>,
    expected_text: &str,
) -> Option<BlockMatch> {
    let event = thread_update_event(frame)?;
    if event["type"].as_str() != Some(ACTIVITY_ITEM_CHANGED_EVENT) {
        return None;
    }
    let item = &event["payload"]["item"];
    let item_id = item["item_id"].as_str()?;
    if item_id == USER_MESSAGE_ID
        || expected_item_id.is_some_and(|wanted| wanted != item_id)
        || item["type"].as_str() != Some(ACTIVITY_ITEM_TYPE_MESSAGE)
    {
        return None;
    }
    let text = item["body"][TEXT_FIELD].as_str()?;
    assert!(
        !text.contains(HELD_TAIL),
        "held tail leaked before server kill: {text:?}"
    );
    if item["status"].as_str() != Some(ACTIVITY_ITEM_STATUS_RUNNING) || text != expected_text {
        return None;
    }
    let run_id = item["run_id"]
        .as_str()
        .expect("assistant item run id")
        .to_string();
    Some(BlockMatch {
        run_id,
        item_id: item_id.to_string(),
    })
}

fn wait_running_block(
    client: &mut WebSocketClient,
    expected_item_id: Option<&str>,
    expected_text: &str,
) -> BlockMatch {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for running block {expected_text:?}"
        );
        let frame = expect_frame(client);
        if let Some(matched) = matching_running_block(&frame, expected_item_id, expected_text) {
            return matched;
        }
    }
}

// Wait past the 400 ms step gate so the second block releases immediately on arrival.
fn wait_past_step_gate(first_seen: Instant) {
    let wait = Duration::from_millis(TEXT_STEP_INTERVAL_MS.saturating_add(STEP_INTERVAL_MARGIN_MS));
    let remaining = (first_seen + wait).saturating_duration_since(Instant::now());
    if !remaining.is_zero() {
        std::thread::sleep(remaining);
    }
}

fn activity_text(item: &ActivityItemRecord) -> &str {
    match record_field(&item.body, TEXT_FIELD) {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("expected text field, got {other:?}"),
    }
}

fn assert_restarted_projection(projection: &JsonValue, run_id: &str, assistant_item_id: &str) {
    let items = projection["items"].as_array().expect("projection items");
    let assistant: Vec<&JsonValue> = items
        .iter()
        .filter(|item| {
            item["item_id"].as_str() != Some(USER_MESSAGE_ID)
                && item["type"].as_str() == Some(ACTIVITY_ITEM_TYPE_MESSAGE)
                && item["run_id"].as_str() == Some(run_id)
        })
        .collect();
    assert_eq!(
        assistant.len(),
        SINGLE_ITEM_COUNT,
        "expected one assistant message item after restart"
    );
    assert_eq!(assistant[0]["item_id"].as_str(), Some(assistant_item_id));
    let text = assistant[0]["body"][TEXT_FIELD]
        .as_str()
        .expect("assistant message text");
    assert_eq!(text, STREAM_TWO_COMMITTED);
    assert!(!text.contains(HELD_TAIL));
}

fn assert_stored_item_and_events(home: &TempHome, run_id: &str, assistant_item_id: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let row_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, assistant_item_id)
        .expect("read activity item row")
        .expect("stored assistant item row");
    let item = read_activity_item_record(&row_text).expect("decode stored assistant item");
    assert_eq!(item.item_id, assistant_item_id);
    assert_eq!(item.run_id.as_deref(), Some(run_id));
    assert_eq!(item.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(activity_text(&item), STREAM_TWO_COMMITTED);
    assert_no_held_tail_in_rows(&store);
    assert_stored_events(&store, assistant_item_id);
}

fn assert_no_held_tail_in_rows(store: &Store) {
    let rows = store
        .read_model_rows(ACTIVITY_ITEM_RECORD_KIND)
        .expect("read activity item rows");
    for row in rows {
        assert!(
            !row.record_text.contains(HELD_TAIL),
            "held tail appeared in stored activity row {}",
            row.key
        );
    }
}

fn assert_stored_events(store: &Store, assistant_item_id: &str) {
    let events = store
        .read_events(&EventFilter::default())
        .expect("read stored events");
    let mut last_text: Option<String> = None;
    for row in events {
        assert!(
            !row.payload.contains(HELD_TAIL),
            "held tail appeared in stored event {}",
            row.event_id
        );
        if row.event_type != ACTIVITY_ITEM_CHANGED_EVENT {
            continue;
        }
        let event: Event = from_text(&row.payload).expect("decode event");
        let payload = ActivityItemChanged::from_value(event.payload).expect("decode item event");
        if payload.item.item_id == assistant_item_id {
            last_text = Some(activity_text(&payload.item).to_string());
        }
    }
    assert_eq!(
        last_text.as_deref(),
        Some(STREAM_TWO_COMMITTED),
        "latest activity item event must hold the last committed block"
    );
}

fn start_streaming_server(
    home: &TempHome,
    second_flag_text: &str,
    end_flag_text: &str,
    pid_file_text: &str,
) -> (RunningServer, WebSocketClient) {
    let workspace = workspace_folder(home);
    let binary = fake_agent_path();
    let arguments = [
        "--turn-script",
        "stream-two-blocks",
        "--stream-second-wait-for",
        second_flag_text,
        "--stream-end-wait-for",
        end_flag_text,
        "--pid-file",
        pid_file_text,
    ];
    let mut server = RunningServer::start(home);
    server.configure_agent(AGENT_COMMAND_ID, &binary, &arguments);
    server.create_project(&workspace);
    server.create_thread();
    let client = open_thread_client(&server);
    (server, client)
}

// Spec 05 A44 and B140: committed blocks survive a mid-turn kill without held tail text.
#[test]
fn spec05_a44_02_committed_text_blocks_survive_mid_turn_kill_without_held_tail() {
    let home = TempHome::new("proof-data-text-restart");
    let second_flag = home.path.join(SECOND_FLAG_FILE);
    let end_flag = home.path.join(END_FLAG_FILE);
    let pid_file = home.path.join(AGENT_PID_FILE);
    let second_flag_text = second_flag.to_string_lossy().into_owned();
    let end_flag_text = end_flag.to_string_lossy().into_owned();
    let pid_file_text = pid_file.to_string_lossy().into_owned();
    let mut cleanup = ProcessCleanupGuard::new(&home, pid_file_text.clone());

    let (server, mut client) =
        start_streaming_server(&home, &second_flag_text, &end_flag_text, &pid_file_text);
    let sent = command_payload(
        server.port,
        &server.session,
        SEND_COMMAND_ID,
        SEND_MESSAGE,
        send_payload(THREAD_ID, USER_MESSAGE_ID, USER_PROMPT, DELIVERY_AUTOMATIC),
    );
    assert!(sent["cursor"].as_i64().is_some());

    let first = wait_running_block(&mut client, None, STREAM_TWO_FIRST_BLOCK);
    let first_seen = Instant::now();
    wait_past_step_gate(first_seen);
    std::fs::write(&second_flag, FLAG_MARKER_BYTES).expect("write second flag");
    let second = wait_running_block(&mut client, Some(&first.item_id), STREAM_TWO_COMMITTED);
    assert_eq!(second.run_id, first.run_id);

    let _killed = server.hard_kill();
    drop(client);
    cleanup.kill_and_wait();

    let restarted = RunningServer::start(&home);
    let projection = thread_projection(restarted.port, &restarted.session, THREAD_ID);
    assert_restarted_projection(&projection, &first.run_id, &first.item_id);
    let _stopped = restarted.stop_in_order();

    assert_stored_item_and_events(&home, &first.run_id, &first.item_id);
}
