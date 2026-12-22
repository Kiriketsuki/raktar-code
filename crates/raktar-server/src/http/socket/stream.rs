//! Per socket stream task for subscriptions, replay and live updates.

use std::collections::VecDeque;

use raktar_wire::{Envelope, ErrorPayload, ErrorTag};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot};

use super::super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::super::respond::{self, REASON_INVALID_CURSOR, REASON_UNKNOWN_THREAD};
use super::super::session::{SCOPE_STATE_READ, SessionAccess};
use super::frames::{self, CATALOG_STREAM, THREAD_STREAM};
use super::window::{FirstQueue, OutputWindow};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

mod catalog;
mod live;

use catalog::subscribe_catalog;
use live::{dispatch_live_event, fill_lag, log_lagged};

const ERROR_STORE_READ: &str = "the subscription could not read the event log";
const ERROR_UPDATE_ENCODE: &str = "could not encode a subscription update";
const ERROR_OUTPUT_WINDOW_FULL: &str = "the subscription output window is full";
const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const UNSUPPORTED_KIND_MESSAGE: &str = "the socket frame kind is not supported";
const ERROR_FRAME_ENCODE_MESSAGE: &str = "could not encode an error frame";
const REPLAY_COUNT_EXTRA: usize = 1;
const DIRECT_FRAME_CAPACITY: usize = 16;
const WAIT_FOR_MARKER_FIELD: &str = "wait_for_marker";

pub(super) struct SubscribeRequest {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) payload: Value,
    pub(super) access: SessionAccess,
}

pub(super) enum StreamCommand {
    Subscribe(SubscribeRequest),
    Unsubscribe {
        id: Option<String>,
    },
    UnsupportedKind {
        id: Option<String>,
        name: String,
    },
    RejectedFrame {
        id: Option<String>,
        name: String,
        payload: ErrorPayload,
    },
}

pub(super) struct CatalogSubscription {
    pub(super) id: String,
    pub(super) cursor: u64,
    pub(super) first: FirstQueue,
    pub(super) window: OutputWindow,
}

impl CatalogSubscription {
    pub(super) fn new(id: String, cursor: u64) -> Self {
        Self {
            id,
            cursor,
            first: FirstQueue::new(),
            window: OutputWindow::new(),
        }
    }

    pub(super) fn pop_next_frame(&mut self) -> Option<Envelope> {
        self.first.pop_front().or_else(|| self.window.pop_front())
    }
}

pub(super) struct StreamState {
    pub(super) subscriptions: Vec<CatalogSubscription>,
    direct: VecDeque<Envelope>,
    next_window: usize,
}

impl StreamState {
    pub(super) fn new() -> Self {
        Self {
            subscriptions: Vec::new(),
            direct: VecDeque::new(),
            next_window: 0,
        }
    }

    pub(super) fn can_accept_control(&self) -> bool {
        self.direct.len() < DIRECT_FRAME_CAPACITY
    }

    pub(super) fn push_direct(&mut self, frame: Envelope) {
        self.direct.push_back(frame);
    }

    fn wrap_next_window(&mut self) {
        if self.next_window >= self.subscriptions.len() {
            self.next_window = 0;
        }
    }

    pub(super) fn next_frame(&mut self) -> Option<Envelope> {
        if let Some(frame) = self.direct.pop_front() {
            return Some(frame);
        }
        let count = self.subscriptions.len();
        for offset in 0..count {
            let index = (self.next_window + offset) % count;
            let Some(subscription) = self.subscriptions.get_mut(index) else {
                continue;
            };
            if let Some(frame) = subscription.pop_next_frame() {
                self.next_window = index.saturating_add(1);
                self.wrap_next_window();
                return Some(frame);
            }
        }
        self.wrap_next_window();
        None
    }

    pub(super) fn remove_subscription(&mut self, id: Option<String>) {
        self.subscriptions
            .retain(|subscription| Some(subscription.id.as_str()) != id.as_deref());
        self.wrap_next_window();
    }
}

pub(super) async fn run_stream_task(
    commands: CommandHandle,
    mut events: broadcast::Receiver<LiveEvent>,
    mut control: mpsc::Receiver<StreamCommand>,
    mut frame_requests: mpsc::Receiver<oneshot::Sender<Envelope>>,
) {
    let mut state = StreamState::new();
    let mut pending_reply: Option<oneshot::Sender<Envelope>> = None;
    loop {
        let (next_state, alive) = deliver_pending_frame(state, &mut pending_reply);
        state = next_state;
        if !alive {
            return;
        }
        let can_accept_request = pending_reply.is_none();
        let can_accept_control = state.can_accept_control();
        let (next_state, alive) = tokio::select! {
            request = frame_requests.recv(), if can_accept_request => match request {
                Some(reply) => {
                    pending_reply = Some(reply);
                    (state, true)
                }
                None => (state, false),
            },
            command = control.recv(), if can_accept_control => match command {
                Some(command) => handle_control(&commands, state, command).await,
                None => (state, false),
            },
            event = events.recv() => match event {
                Ok(live) => dispatch_live_event(state, live),
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    log_lagged(skipped);
                    fill_lag(&commands, state).await
                }
                Err(broadcast::error::RecvError::Closed) => (state, false),
            },
        };
        state = next_state;
        if !alive {
            return;
        }
    }
}

fn deliver_pending_frame(
    mut state: StreamState,
    pending_reply: &mut Option<oneshot::Sender<Envelope>>,
) -> (StreamState, bool) {
    let Some(reply) = pending_reply.take() else {
        return (state, true);
    };
    match state.next_frame() {
        Some(frame) => {
            if reply.send(frame).is_err() {
                tracing::debug!(
                    component = COMPONENT,
                    event = "socket_frame_reply_dropped",
                    message = "socket writer dropped a frame request"
                );
                return (state, false);
            }
        }
        None => *pending_reply = Some(reply),
    }
    (state, true)
}

async fn handle_control(
    commands: &CommandHandle,
    mut state: StreamState,
    command: StreamCommand,
) -> (StreamState, bool) {
    state.wrap_next_window();
    match command {
        StreamCommand::Subscribe(request) => handle_subscribe(commands, state, request).await,
        StreamCommand::Unsubscribe { id } => {
            state.remove_subscription(id);
            (state, true)
        }
        StreamCommand::UnsupportedKind { id, name } => {
            let payload = ErrorPayload::new(ErrorTag::InvalidRequest, UNSUPPORTED_KIND_MESSAGE);
            let alive = queue_error(&mut state, id, &name, payload);
            (state, alive)
        }
        StreamCommand::RejectedFrame { id, name, payload } => {
            let alive = queue_error(&mut state, id, &name, payload);
            (state, alive)
        }
    }
}

async fn handle_subscribe(
    commands: &CommandHandle,
    mut state: StreamState,
    request: SubscribeRequest,
) -> (StreamState, bool) {
    let plan = match plan_subscription(&request, &state.subscriptions) {
        Ok(plan) => plan,
        Err(payload) => {
            let alive = queue_error(&mut state, request.id, &request.name, payload);
            return (state, alive);
        }
    };
    match plan {
        SubscriptionPlan::UnknownThread => {
            let payload = respond::reason_payload(
                ErrorTag::NotFound,
                UNKNOWN_THREAD_MESSAGE,
                REASON_UNKNOWN_THREAD,
            );
            let alive = queue_error(&mut state, request.id, &request.name, payload);
            (state, alive)
        }
        SubscriptionPlan::Catalog {
            id,
            cursor,
            wait_for_marker,
        } => subscribe_catalog(commands, state, id, cursor, wait_for_marker).await,
    }
}

enum SubscriptionPlan {
    Catalog {
        id: String,
        cursor: Option<u64>,
        wait_for_marker: bool,
    },
    UnknownThread,
}

fn plan_subscription(
    request: &SubscribeRequest,
    subscriptions: &[CatalogSubscription],
) -> Result<SubscriptionPlan, ErrorPayload> {
    let Some(id) = request.id.as_deref().filter(|id| !id.is_empty()) else {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is missing",
        ));
    };
    if request.name != CATALOG_STREAM && request.name != THREAD_STREAM {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "unknown subscription stream",
        ));
    }
    if !request.access.has_scope(SCOPE_STATE_READ) {
        return Err(respond::scope_denied_payload(SCOPE_STATE_READ));
    }
    let cursor = parse_subscribe_cursor(&request.payload)?;
    parse_optional_bool(&request.payload, "stream_text")?;
    let wait_for_marker = parse_optional_bool(&request.payload, WAIT_FOR_MARKER_FIELD)?;
    if request.name == THREAD_STREAM {
        parse_thread_id(&request.payload)?;
    }
    if subscriptions
        .iter()
        .any(|subscription| subscription.id == id)
    {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is already in use",
        ));
    }
    if request.name == THREAD_STREAM {
        return Ok(SubscriptionPlan::UnknownThread);
    }
    Ok(SubscriptionPlan::Catalog {
        id: id.to_string(),
        cursor,
        wait_for_marker,
    })
}

fn parse_subscribe_cursor(payload: &Value) -> Result<Option<u64>, ErrorPayload> {
    let Some(value) = payload.get("cursor") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    match value.as_u64() {
        Some(cursor) => Ok(Some(cursor)),
        None => Err(respond::reason_payload(
            ErrorTag::InvalidRequest,
            "the cursor is not valid",
            REASON_INVALID_CURSOR,
        )),
    }
}

fn parse_optional_bool(payload: &Value, field: &str) -> Result<bool, ErrorPayload> {
    match payload.get(field) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscribe payload is not valid",
        )),
    }
}

fn parse_thread_id(payload: &Value) -> Result<(), ErrorPayload> {
    match payload.get("thread_id") {
        Some(Value::String(thread_id)) if id_within_limit(thread_id) => Ok(()),
        Some(Value::String(_)) => Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            ID_TOO_LONG_MESSAGE,
        )),
        _ => Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the thread id is missing",
        )),
    }
}

pub(super) fn error_frame(
    id: Option<String>,
    name: &str,
    payload: &ErrorPayload,
) -> Option<Envelope> {
    let frame = frames::error_frame(id, name, payload);
    if frame.is_none() {
        tracing::error!(
            component = COMPONENT,
            event = "socket_error_encode_failed",
            error_tag = "internal-error",
            message = ERROR_FRAME_ENCODE_MESSAGE
        );
    }
    frame
}

pub(super) fn queue_error(
    state: &mut StreamState,
    id: Option<String>,
    name: &str,
    payload: ErrorPayload,
) -> bool {
    let Some(frame) = error_frame(id, name, &payload) else {
        return false;
    };
    state.push_direct(frame);
    true
}

#[cfg(test)]
mod tests {
    use super::super::frames;
    use super::super::window::{SUBSCRIPTION_WINDOW_MAX_ITEMS, WindowPush};
    use super::catalog::{
        ReplayError, build_catalog_replay, catalog_snapshot_frame, cursor_only_update_envelope,
    };
    use super::live::dispatch_live_event;
    use super::{CatalogSubscription, StreamState};
    use crate::command_task::LiveEvent;
    use raktar_messages::{Event, Value};
    use raktar_store::StoredEvent;
    use raktar_wire::{CATALOG_REPLAY_MAX_BYTES, EnvelopeKind};
    use serde_json::json;

    const NON_CATALOG_STREAM: &str = "environment:test";
    const CATALOG_STREAM: &str = "thread:test";
    const NON_CATALOG_TYPE: &str = "environment.display_name_set";
    const BIG_EVENT_TYPE_BYTES: usize = 4_500_000;

    fn stored(seq: i64, stream: &str, event_type: String) -> StoredEvent {
        StoredEvent {
            seq,
            event_id: format!("event-{seq}"),
            command_id: None,
            stream: stream.to_string(),
            stream_position: 1,
            event_type,
            occurred_at: 0,
            run_id: None,
            turn_step_id: None,
            payload: String::new(),
            schema_version: 1,
        }
    }

    fn catalog_live(sequence: i64) -> LiveEvent {
        LiveEvent {
            sequence,
            event: Event {
                event_sequence: 0,
                event_id: format!("event-{sequence}"),
                command_id: None,
                stream: CATALOG_STREAM.to_string(),
                stream_position: 1,
                event_type: "thread.changed".to_string(),
                occurred_at: "2027-01-01T00:00:00Z".to_string(),
                run_id: None,
                turn_step_id: None,
                payload: Value::Record(Vec::new()),
            },
        }
    }

    fn full_subscription(id: &str) -> CatalogSubscription {
        let mut subscription = CatalogSubscription::new(id.to_string(), 0);
        let limit = u64::try_from(SUBSCRIPTION_WINDOW_MAX_ITEMS).expect("limit");
        for cursor in 1..=limit {
            let frame = cursor_only_update_envelope(id, cursor).expect("frame");
            assert!(!matches!(
                subscription.window.push(frame),
                WindowPush::Overflow
            ));
        }
        subscription
    }

    fn held_subscription(id: &str) -> CatalogSubscription {
        let mut subscription = CatalogSubscription::new(id.to_string(), 0);
        let snapshot = catalog_snapshot_frame(id, 0).expect("snapshot");
        subscription.first.push(snapshot);
        let marker = frames::marker_frame(id, frames::CATALOG_STREAM, None).expect("marker");
        subscription.first.push(marker);
        subscription
    }

    #[test]
    fn non_catalog_event_replays_as_a_cursor_only_update() {
        let events = [stored(4, NON_CATALOG_STREAM, NON_CATALOG_TYPE.to_string())];
        let replay = build_catalog_replay("sub", 3, &events).expect("replay");
        assert_eq!(replay.cursor, 4);
        assert_eq!(replay.frames.len(), 1);
        let frame = &replay.frames[0];
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.payload, json!({"cursor": 4}));
    }

    #[test]
    fn catalog_replay_over_the_byte_bound_falls_back_to_a_snapshot() {
        let big_type = "a".repeat(BIG_EVENT_TYPE_BYTES);
        let events = [
            stored(1, CATALOG_STREAM, big_type.clone()),
            stored(2, CATALOG_STREAM, big_type),
        ];
        assert!(BIG_EVENT_TYPE_BYTES * events.len() > CATALOG_REPLAY_MAX_BYTES);
        assert!(matches!(
            build_catalog_replay("sub", 0, &events),
            Err(ReplayError::SnapshotFallback)
        ));
    }

    #[test]
    fn a37_b185_live_update_waits_after_first_frames_in_cursor_order() {
        let mut state = StreamState::new();
        state.subscriptions = vec![held_subscription("sub")];
        let (mut state, alive) = dispatch_live_event(state, catalog_live(1));
        assert!(alive);
        let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].kind, EnvelopeKind::Snapshot);
        assert_eq!(frames[1].kind, EnvelopeKind::Marker);
        assert_eq!(frames[2].kind, EnvelopeKind::Update);
        assert_eq!(frames[2].payload["cursor"], 1);
    }

    #[test]
    fn a38_b187_first_frames_held_overflow_ends_only_that_subscription() {
        let mut state = StreamState::new();
        state.subscriptions = vec![
            held_subscription("held"),
            CatalogSubscription::new("healthy".to_string(), 1_000),
        ];
        for sequence in 1..=1_001 {
            let (next, alive) = dispatch_live_event(state, catalog_live(sequence));
            state = next;
            assert!(alive);
        }
        let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        let error = frames
            .iter()
            .find(|frame| frame.id.as_deref() == Some("held") && frame.kind == EnvelopeKind::Error)
            .expect("held error");
        assert_eq!(error.payload["tag"], "internal-error");
        assert_eq!(error.payload["retryable"], true);
        assert_eq!(error.payload["details"]["reason"], "window-full");
        assert!(!frames.iter().any(|frame| {
            frame.id.as_deref() == Some("held") && frame.kind != EnvelopeKind::Error
        }));
        assert!(frames.iter().any(|frame| {
            frame.id.as_deref() == Some("healthy")
                && frame.kind == EnvelopeKind::Update
                && frame.payload["cursor"] == 1_001
        }));

        let (mut state, alive) = dispatch_live_event(state, catalog_live(1_002));
        assert!(alive);
        let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].id.as_deref(), Some("healthy"));
        assert_eq!(frames[0].payload["cursor"], 1_002);
    }

    #[test]
    fn b7_e16_overflow_fails_only_the_full_subscription_and_keeps_the_other() {
        let mut state = StreamState::new();
        state.subscriptions = vec![
            full_subscription("full"),
            CatalogSubscription::new("healthy".to_string(), 0),
        ];
        let (mut state, alive) = dispatch_live_event(state, catalog_live(1_001));
        assert!(alive);
        let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        assert!(frames.iter().any(|frame| {
            frame.id.as_deref() == Some("healthy")
                && frame.kind == EnvelopeKind::Update
                && frame.payload["cursor"] == 1_001
        }));
        assert!(!frames.iter().any(|frame| {
            frame.id.as_deref() == Some("full")
                && frame.kind == EnvelopeKind::Update
                && frame.payload["cursor"] == 1_001
        }));
        let error = frames
            .iter()
            .find(|frame| frame.id.as_deref() == Some("full") && frame.kind == EnvelopeKind::Error)
            .expect("full subscription error");
        assert_eq!(error.name, "catalog");
        assert_eq!(error.payload["tag"], "internal-error");
        assert_eq!(error.payload["retryable"], true);
        assert_eq!(error.payload["details"]["reason"], "window-full");

        let (mut state, alive) = dispatch_live_event(state, catalog_live(1_002));
        assert!(alive);
        let frames: Vec<_> = std::iter::from_fn(|| state.next_frame()).collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].id.as_deref(), Some("healthy"));
        assert_eq!(frames[0].payload["cursor"], 1_002);
        assert_eq!(
            state.subscriptions.first().map(|sub| sub.id.as_str()),
            Some("healthy")
        );
    }

    #[test]
    fn a23_b143_b144_b145_marker_cursor_depends_on_stream_and_replay() {
        assert_eq!(
            frames::marker_cursor(frames::CATALOG_STREAM, true, 7),
            Some(7)
        );
        assert_eq!(
            frames::marker_cursor(frames::CATALOG_STREAM, false, 7),
            None
        );
        assert_eq!(frames::marker_cursor(frames::THREAD_STREAM, true, 7), None);
        assert_eq!(frames::marker_cursor(frames::THREAD_STREAM, false, 7), None);
    }
}
