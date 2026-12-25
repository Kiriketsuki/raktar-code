//! Integration tests for spec 14 rule 14-A10-04 (E9, A10).

use std::time::{Duration, Instant};

use raktar_app::stream_controller::{
    STREAM_RETRY_FIRST, STREAM_RETRY_MAX, StreamAction, StreamController,
};
use raktar_client::{
    ClientError, FailureReason, NOTE_DELAY, ThreadNote, ThreadPhase, ThreadStreamEvent,
};
use raktar_wire::{ErrorPayload, ErrorTag, ThreadSnapshot};
use serde_json::json;

const THREAD_ID: &str = "t1";
const THREAD_TITLE: &str = "Alpha";
const INITIAL_CURSOR: u64 = 7;
const RESET_CURSOR: u64 = 8;
const FIRST_RETRY_MS: u64 = 250;
const SECOND_RETRY_MS: u64 = 500;
const MAX_RETRY_SECS: u64 = 30;
const AUTH_WAIT_SECS: u64 = 90;
const ONE_MILLIS: Duration = Duration::from_millis(1);
const ERROR_CAUSE: &str = "boom";
const TRANSPORT_CAUSE: &str = "drop";
const AUTH_CAUSE: &str = "denied";
const THREAD_RETRY_WAITS_MS: [u64; 9] = [
    FIRST_RETRY_MS,
    SECOND_RETRY_MS,
    1_000,
    2_000,
    4_000,
    8_000,
    16_000,
    30_000,
    30_000,
];
const TRANSPORT_RETRY_WAITS_MS: [u64; 2] = [FIRST_RETRY_MS, SECOND_RETRY_MS];

fn thread_snapshot(cursor: u64) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor,
        projection: json!({"thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE}}),
        older_page_token: None,
        has_older_items: None,
    }
}

fn open_thread_stream(now: Instant, cursor: u64) -> StreamController {
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some(THREAD_ID.to_string()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot(cursor)), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    controller
}

fn assert_subscribe_thread(actions: &[StreamAction], cursor: u64) {
    assert!(actions.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: Some(expected),
            stream_text: true,
        } if thread_id == THREAD_ID && *expected == cursor
    )));
}

fn assert_wait_and_retry(
    controller: &mut StreamController,
    now: Instant,
    wait: Duration,
    cursor: u64,
    check_note: bool,
) -> Instant {
    if check_note && wait > NOTE_DELAY {
        assert!(controller.tick(now + NOTE_DELAY).is_empty());
        let noted = controller.thread_data().expect("thread data");
        assert_eq!(noted.note, Some(ThreadNote::Failed));
    }
    let before = wait.saturating_sub(ONE_MILLIS);
    assert!(controller.tick(now + before).is_empty());
    let retry = controller.tick(now + wait);
    assert_subscribe_thread(&retry, cursor);
    now + wait
}

fn assert_no_auth_retry(event: ThreadStreamEvent) {
    let now = Instant::now();
    let mut controller = open_thread_stream(now, INITIAL_CURSOR);
    let actions = controller.thread_event(event, now);
    assert!(actions.is_empty());
    let data = controller.thread_data().expect("thread data");
    assert!(data.has_projection);
    assert_eq!(
        data.failure.as_ref().map(|item| item.cause.as_str()),
        Some(AUTH_CAUSE)
    );
    assert!(controller.tick(now + STREAM_RETRY_FIRST).is_empty());
    assert!(
        controller
            .tick(now + Duration::from_secs(AUTH_WAIT_SECS))
            .is_empty()
    );
}

// Covers 14-A10-04 (E9, A10): thread retry waits double up to 30 seconds.
#[test]
fn a10_e9_thread_error_retries_double_up_to_thirty_seconds() {
    assert_eq!(STREAM_RETRY_FIRST, Duration::from_millis(FIRST_RETRY_MS));
    assert_eq!(STREAM_RETRY_MAX, Duration::from_secs(MAX_RETRY_SECS));
    let mut now = Instant::now();
    let mut controller = open_thread_stream(now, INITIAL_CURSOR);
    for wait_ms in THREAD_RETRY_WAITS_MS {
        let error = ErrorPayload::new(ErrorTag::InternalError, ERROR_CAUSE);
        let actions = controller.thread_event(ThreadStreamEvent::Error(error), now);
        assert!(actions.is_empty());
        let data = controller.thread_data().expect("thread data");
        assert!(data.has_projection);
        assert_eq!(
            data.failure.as_ref().map(|item| item.cause.as_str()),
            Some(ERROR_CAUSE)
        );
        let wait = Duration::from_millis(wait_ms);
        now = assert_wait_and_retry(&mut controller, now, wait, INITIAL_CURSOR, true);
    }
}

// Covers 14-A10-04 (E9, A10): close and transport errors double, and items reset waits.
#[test]
fn a10_e9_thread_closed_doubles_up_to_cap_and_item_resets_wait() {
    let mut now = Instant::now();
    let mut controller = open_thread_stream(now, INITIAL_CURSOR);
    for wait_ms in THREAD_RETRY_WAITS_MS {
        let actions = controller.thread_event(ThreadStreamEvent::Closed, now);
        assert!(actions.is_empty());
        let data = controller.thread_data().expect("thread data");
        assert_eq!(data.phase, ThreadPhase::Held);
        assert!(data.has_projection);
        let wait = Duration::from_millis(wait_ms);
        now = assert_wait_and_retry(&mut controller, now, wait, INITIAL_CURSOR, false);
    }
    let _ = controller.thread_event(
        ThreadStreamEvent::Snapshot(thread_snapshot(RESET_CURSOR)),
        now,
    );
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    let actions = controller.thread_event(ThreadStreamEvent::Closed, now);
    assert!(actions.is_empty());
    now = assert_wait_and_retry(
        &mut controller,
        now,
        STREAM_RETRY_FIRST,
        RESET_CURSOR,
        false,
    );

    let mut transport_controller = open_thread_stream(now, INITIAL_CURSOR);
    for wait_ms in TRANSPORT_RETRY_WAITS_MS {
        let failure = ClientError::transport(FailureReason::ConnectionBreak, TRANSPORT_CAUSE);
        let actions = transport_controller.thread_event(ThreadStreamEvent::Failed(failure), now);
        assert!(actions.is_empty());
        let data = transport_controller.thread_data().expect("thread data");
        assert!(data.has_projection);
        assert_eq!(
            data.failure.as_ref().map(|item| item.cause.as_str()),
            Some(TRANSPORT_CAUSE)
        );
        let wait = Duration::from_millis(wait_ms);
        now = assert_wait_and_retry(&mut transport_controller, now, wait, INITIAL_CURSOR, false);
    }
}

// Covers 14-A10-04 (E9, A10): authorization failures do not schedule a retry.
#[test]
fn a10_e9_thread_authorization_failures_do_not_retry() {
    let scope_error = ErrorPayload::new(ErrorTag::ScopeDenied, AUTH_CAUSE);
    let unauth_error = ErrorPayload::new(ErrorTag::Unauthenticated, AUTH_CAUSE);
    let cases = [
        ThreadStreamEvent::Error(scope_error.clone()),
        ThreadStreamEvent::Error(unauth_error.clone()),
        ThreadStreamEvent::Failed(ClientError::server(scope_error)),
        ThreadStreamEvent::Failed(ClientError::server(unauth_error)),
    ];
    for event in cases {
        assert_no_auth_retry(event);
    }
}
