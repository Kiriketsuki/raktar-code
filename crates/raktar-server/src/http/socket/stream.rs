//! Per socket stream task for subscriptions, replay and live updates.

use std::collections::VecDeque;

use raktar_wire::{Envelope, ErrorPayload, ErrorTag};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot};

use super::super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::super::respond::{self, REASON_INVALID_CURSOR, REASON_UNKNOWN_THREAD};
use super::super::session::{SCOPE_STATE_READ, SessionAccess};
use super::frames::{self, CATALOG_STREAM, THREAD_STREAM};
use super::window::OutputWindow;
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

mod catalog;
pub(super) mod first;
mod live;

use catalog::subscribe_catalog;
use first::FirstQueue;
use live::{dispatch_live_event, fill_lag, internal_error, log_lagged};

const ERROR_STORE_READ: &str = "the subscription could not read the event log";
const ERROR_UPDATE_ENCODE: &str = "could not encode a subscription update";
const ERROR_OUTPUT_WINDOW_FULL: &str = "the subscription output window is full";
const ERROR_SNAPSHOT_PART: &str = "could not build the next snapshot part";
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

    fn pop_next_frame(&mut self) -> PopFrame {
        match self.first.pop_front() {
            Ok(Some(frame)) => PopFrame::Frame(frame),
            Ok(None) => match self.window.pop_front() {
                Some(frame) => PopFrame::Frame(frame),
                None => PopFrame::Empty,
            },
            Err(_) => {
                self.first.clear();
                self.window.clear();
                PopFrame::Failed
            }
        }
    }
}

enum PopFrame {
    Frame(Envelope),
    Empty,
    Failed,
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
            match subscription.pop_next_frame() {
                PopFrame::Frame(frame) => {
                    self.next_window = index.saturating_add(1);
                    self.wrap_next_window();
                    return Some(frame);
                }
                PopFrame::Empty => {}
                PopFrame::Failed => {
                    let id = subscription.id.clone();
                    return self.fail_subscription(index, id);
                }
            }
        }
        self.wrap_next_window();
        None
    }

    fn fail_subscription(&mut self, index: usize, id: String) -> Option<Envelope> {
        if index < self.subscriptions.len() {
            self.subscriptions.remove(index);
        }
        self.wrap_next_window();
        let payload = internal_error(ERROR_SNAPSHOT_PART);
        if !queue_error(self, Some(id), CATALOG_STREAM, payload) {
            return None;
        }
        self.direct.pop_front()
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
mod tests;
