//! Spec 03 A2, B5, E7 server full-disk and I/O commit failure tests.

mod common;

use std::io;
use std::sync::{Mutex, OnceLock};

use common::catalog::{BASE_SECONDS, PROJECT_ID, seed_ready_project, test_clock};
use common::http::{send_command, start_session};
use common::rig::{RIG_SECRET, Rig, token_for_seconds};
use common::thread_support::{accepted_create, create_thread};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ATTEMPT_RECORD_KIND, DecisionState, RUN_RECORD_KIND,
    THREAD_RECORD_KIND,
};
use raktar_server::state_home;
use raktar_store::test_support::SQLITE_IOERR_CODE;
use raktar_store::{EventFilter, ReadModelRow, Store};
use raktar_wire::{DELIVERY_AUTOMATIC, RENAME_THREAD, SEND_MESSAGE};
use serde_json::{Value, json};
use tracing_subscriber::fmt::MakeWriter;

const THREAD_ID: &str = "thread-full-disk-603";
const FULL_DISK_COMMAND_ID: &str = "cmd-full-disk-603";
const IO_ERROR_COMMAND_ID: &str = "cmd-io-error-603";
const FULL_DISK_MESSAGE_ID: &str = "msg-full-disk-603";
const IO_ERROR_MESSAGE_ID: &str = "msg-io-error-603";
const FULL_DISK_PERSON_TEXT: &str = "private-person-text-full-disk-603";
const IO_ERROR_PERSON_TEXT: &str = "private-person-text-io-error-603";
const FULL_DISK_FILL_BYTES: usize = 64 * 1024;
const HTTP_INTERNAL_ERROR: u16 = 500;
const HTTP_OK: u16 = 200;
const DISK_FULL_TAG: &str = "disk-full";
const IO_TAG: &str = "io";
const DISK_FULL_MESSAGE: &str = "database disk is full";
const IO_ERROR_MESSAGE: &str = "database i/o error";
const STORE_COMMIT_FAILED_EVENT: &str = "store_commit_failed";
const COMMAND_FAILED_EVENT: &str = "command_failed";
const INTERNAL_ERROR_WIRE_TAG: &str = "internal-error";

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("install log capture subscriber");
    });
}

fn clear_captured_logs() {
    match CAPTURED_LOGS.lock() {
        Ok(mut logs) => logs.clear(),
        Err(poisoned) => poisoned.into_inner().clear(),
    }
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct StateSnapshot {
    latest_sequence: i64,
    event_count: usize,
    threads: Vec<ReadModelRow>,
    runs: Vec<ReadModelRow>,
    attempts: Vec<ReadModelRow>,
    items: Vec<ReadModelRow>,
    action_count: usize,
    decision_state: DecisionState,
}

async fn take_snapshot(rig: &Rig) -> StateSnapshot {
    let store = rig.system.store_handle();
    let latest_sequence = store.latest_sequence().await.expect("latest sequence");
    let event_count = store
        .read_events(EventFilter::default())
        .await
        .expect("read events")
        .len();
    let threads = store
        .read_model_rows(THREAD_RECORD_KIND)
        .await
        .expect("thread rows");
    let runs = store
        .read_model_rows(RUN_RECORD_KIND)
        .await
        .expect("run rows");
    let attempts = store
        .read_model_rows(ATTEMPT_RECORD_KIND)
        .await
        .expect("attempt rows");
    let items = store
        .read_model_rows(ACTIVITY_ITEM_RECORD_KIND)
        .await
        .expect("activity rows");
    let action_count = Store::open(state_home::database_path(&rig.home.path))
        .expect("open raw store")
        .actions()
        .expect("actions")
        .len();
    let decision_state = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("decision state");
    StateSnapshot {
        latest_sequence,
        event_count,
        threads,
        runs,
        attempts,
        items,
        action_count,
        decision_state,
    }
}

fn start_http_session(rig: &Rig) -> String {
    let startup_token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &startup_token);
    assert_eq!(response.status, HTTP_OK);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn send_message_payload(message_id: &str, text: &str) -> Value {
    json!({
        "thread_id": THREAD_ID,
        "message_id": message_id,
        "text": text,
        "delivery": DELIVERY_AUTOMATIC,
    })
}

fn assert_internal_error_response(response: &common::http::Response, command_id: &str) {
    assert_eq!(response.status, HTTP_INTERNAL_ERROR);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["id"], command_id);
    assert_eq!(envelope["name"], SEND_MESSAGE);
    assert_eq!(envelope["payload"]["tag"], INTERNAL_ERROR_WIRE_TAG);
}

fn assert_failure_logs(
    logs: &str,
    command_id: &str,
    expected_tag: &str,
    expected_message: &str,
    forbidden: &[&str],
) {
    for secret_or_text in forbidden {
        assert!(
            !logs.contains(secret_or_text),
            "server log leaked forbidden text {secret_or_text:?}: {logs}"
        );
    }
    let parsed: Vec<Value> = logs
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("json log line"))
        .collect();
    assert!(
        parsed.iter().any(|entry| {
            entry["event"] == STORE_COMMIT_FAILED_EVENT
                && entry["error_tag"] == expected_tag
                && entry["message"] == expected_message
        }),
        "missing {STORE_COMMIT_FAILED_EVENT} for {expected_tag}: {parsed:?}"
    );
    assert!(
        parsed.iter().any(|entry| {
            entry["event"] == COMMAND_FAILED_EVENT
                && entry["error_tag"] == expected_tag
                && entry["command_id"] == command_id
        }),
        "missing {COMMAND_FAILED_EVENT} for {expected_tag}: {parsed:?}"
    );
}

async fn assert_command_absent(rig: &Rig, command_id: &str) {
    let record = rig
        .system
        .store_handle()
        .read_command_record(command_id)
        .await
        .expect("read command record");
    assert_eq!(record, None, "failed command {command_id} left a record");
}

async fn verify_full_disk_failure(rig: &Rig, session_token: &str, baseline: &StateSnapshot) {
    let store = rig.system.store_handle();
    clear_captured_logs();
    let previous_limit = store.cap_pages_for_test().await.expect("cap pages");
    let full_disk_text = format!(
        "{FULL_DISK_PERSON_TEXT} {}",
        "x".repeat(FULL_DISK_FILL_BYTES)
    );
    let response = send_command(
        rig.port,
        session_token,
        FULL_DISK_COMMAND_ID,
        SEND_MESSAGE,
        send_message_payload(FULL_DISK_MESSAGE_ID, &full_disk_text),
    );
    assert_internal_error_response(&response, FULL_DISK_COMMAND_ID);
    store
        .set_max_page_count_for_test(previous_limit)
        .await
        .expect("restore max page count");
    assert_eq!(&take_snapshot(rig).await, baseline);
    assert_command_absent(rig, FULL_DISK_COMMAND_ID).await;
    assert_failure_logs(
        &captured_logs(),
        FULL_DISK_COMMAND_ID,
        DISK_FULL_TAG,
        DISK_FULL_MESSAGE,
        &[FULL_DISK_PERSON_TEXT, RIG_SECRET, session_token],
    );
}

async fn verify_io_error_failure(rig: &Rig, session_token: &str, baseline: &StateSnapshot) {
    let store = rig.system.store_handle();
    clear_captured_logs();
    store
        .fail_next_commit_with_sqlite_code(SQLITE_IOERR_CODE)
        .await
        .expect("arm io fault");
    let response = send_command(
        rig.port,
        session_token,
        IO_ERROR_COMMAND_ID,
        SEND_MESSAGE,
        send_message_payload(IO_ERROR_MESSAGE_ID, IO_ERROR_PERSON_TEXT),
    );
    assert_internal_error_response(&response, IO_ERROR_COMMAND_ID);
    assert_eq!(&take_snapshot(rig).await, baseline);
    assert_command_absent(rig, IO_ERROR_COMMAND_ID).await;
    assert_failure_logs(
        &captured_logs(),
        IO_ERROR_COMMAND_ID,
        IO_TAG,
        IO_ERROR_MESSAGE,
        &[IO_ERROR_PERSON_TEXT, RIG_SECRET, session_token],
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a2_b5_e7_server_full_disk_and_io_commit_failures_log_cause_and_roll_back() {
    install_log_capture();
    let rig = Rig::spawn("full-disk-603", test_clock())
        .await
        .ready()
        .await;
    seed_ready_project(&rig, PROJECT_ID, "Project").await;
    let created = create_thread(
        &rig.system.handle(),
        "cmd-seed-thread",
        Some(THREAD_ID),
        PROJECT_ID,
        "Seed Thread",
    )
    .await;
    accepted_create(&created);
    let session_token = start_http_session(&rig);
    let baseline = take_snapshot(&rig).await;

    verify_full_disk_failure(&rig, &session_token, &baseline).await;
    verify_io_error_failure(&rig, &session_token, &baseline).await;

    let rename_after_full = send_command(
        rig.port,
        &session_token,
        FULL_DISK_COMMAND_ID,
        RENAME_THREAD,
        json!({"thread_id": THREAD_ID, "title": "Renamed After Full Disk"}),
    );
    assert_eq!(rename_after_full.status, HTTP_OK);
    let rename_after_io = send_command(
        rig.port,
        &session_token,
        IO_ERROR_COMMAND_ID,
        RENAME_THREAD,
        json!({"thread_id": THREAD_ID, "title": "Renamed After IO Error"}),
    );
    assert_eq!(rename_after_io.status, HTTP_OK);
    rig.shutdown().await;
}
