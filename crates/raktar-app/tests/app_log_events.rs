use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::route_view::ThreadData;
use raktar_app::stream_controller::StreamController;
use raktar_app::timeline_model::TimelineModel;
use raktar_client::{ThreadPhase, ThreadStreamEvent};
use raktar_wire::{ThreadSnapshot, ThreadUpdate};
use serde_json::json;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const EVENT_SECRET: &str = "secret-event-content";
const ITEM_SECRET: &str = "secret-item-content";
const KNOWN_TYPES: [&str; 14] = [
    "reasoning",
    "error",
    "notice",
    "command",
    "file_read",
    "file_change",
    "search",
    "web_search",
    "other_tool",
    "plan",
    "proposed_plan",
    "request",
    "tool",
    "approval_request",
];
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn temp_home() -> PathBuf {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("raktar-app-log-events-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).expect("create temp home");
    path
}

fn unknown_update(cursor: u64, event_type: &str) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: Some(json!({
            "type": event_type,
            "payload": {"text": EVENT_SECRET}
        })),
        text_chunk: None,
    }
}

fn snapshot(thread_id: &str) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor: 1,
        projection: json!({
            "thread": {"thread_id": thread_id, "title": "Alpha"},
            "runs": [],
            "pending_requests": [],
            "items": []
        }),
        older_page_token: None,
        has_older_items: None,
    }
}

fn read_logs(logs: &Path) -> String {
    let Ok(entries) = fs::read_dir(logs) else {
        return String::new();
    };
    let mut text = String::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if raktar_app::app_log::is_log_file_name(&name)
            && let Ok(bytes) = fs::read_to_string(entry.path())
        {
            text.push_str(&bytes);
        }
    }
    text
}

fn wait_for_text(logs: &Path, needle: &str) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let text = read_logs(logs);
        if text.contains(needle) {
            return text;
        }
        assert!(Instant::now() < deadline, "log text not found: {needle}");
        thread::sleep(POLL_INTERVAL);
    }
}

fn log_unknown_thread_events(controller: &mut StreamController, now: Instant) {
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(snapshot("t1")), now);
    let _ = controller.thread_event(
        ThreadStreamEvent::Update(unknown_update(2, "mystery_event")),
        now,
    );
    let _ = controller.thread_event(
        ThreadStreamEvent::Update(unknown_update(3, "mystery_event")),
        now,
    );
    let _ = controller.thread_event(
        ThreadStreamEvent::Update(unknown_update(4, "other_event")),
        now,
    );
    let _ = controller.route_changed(Some("t2".to_string()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(snapshot("t2")), now);
    let _ = controller.thread_event(
        ThreadStreamEvent::Update(unknown_update(2, "mystery_event")),
        now,
    );
}

fn log_unknown_timeline_items() {
    let mut model = TimelineModel::new();
    model.open_thread(Some("t1".to_string()));
    let mut items = vec![
        json!({"item_id": "i1", "ordinal": 1, "type": "mystery_item", "status": "running",
             "body": {"role": "assistant", "text": ITEM_SECRET}}),
        json!({"item_id": "i2", "ordinal": 2, "type": "mystery_item", "status": "running",
             "body": {"role": "assistant", "text": ITEM_SECRET}}),
        json!({"item_id": "i3", "ordinal": 3, "type": "other_item", "status": "running", "body": {}}),
    ];
    for (index, item_type) in KNOWN_TYPES.iter().enumerate() {
        items.push(json!({
            "item_id": format!("k{index}"),
            "ordinal": 10 + index,
            "type": item_type,
            "status": "running",
            "body": {}
        }));
    }
    let projection = json!({
        "thread": {"thread_id": "t1"},
        "runs": [],
        "pending_requests": [],
        "items": items
    });
    let data = ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    };
    let _ = model.apply_thread_data(Some(&data));
}

fn count_lines(text: &str, needle: &str) -> usize {
    text.lines().filter(|line| line.contains(needle)).count()
}

#[test]
fn unknown_events_log_type_and_thread_once_without_content() {
    let home = temp_home();
    raktar_app::app_log_writer::start_app_log(&home);
    let logs = home.join("logs");
    let now = Instant::now();
    log_unknown_thread_events(&mut StreamController::new(), now);
    log_unknown_timeline_items();
    let text = wait_for_text(&logs, "type=other_item thread_id=t1");
    assert_eq!(count_lines(&text, "event=unknown_thread_event"), 3);
    assert_eq!(count_lines(&text, "type=mystery_event thread_id=t1"), 1);
    assert_eq!(count_lines(&text, "type=mystery_event thread_id=t2"), 1);
    assert_eq!(count_lines(&text, "type=other_event thread_id=t1"), 1);
    assert_eq!(count_lines(&text, "event=unknown_timeline_item"), 2);
    assert_eq!(count_lines(&text, "type=mystery_item thread_id=t1"), 1);
    assert_eq!(count_lines(&text, "type=other_item thread_id=t1"), 1);
    assert!(!text.contains(EVENT_SECRET));
    assert!(!text.contains(ITEM_SECRET));
    for item_type in KNOWN_TYPES {
        assert!(!text.contains(&format!("event=unknown_timeline_item type={item_type} ")));
    }
    let _ = fs::remove_dir_all(home);
}
