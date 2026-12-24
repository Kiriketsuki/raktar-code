//! Per socket stream task for subscriptions, replay and live updates.

use std::collections::VecDeque;
use std::sync::Arc;

use raktar_wire::{Envelope, ErrorPayload, ErrorTag};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot};

use super::super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::super::respond::{self, REASON_INVALID_CURSOR};
use super::super::session::{SCOPE_STATE_READ, SessionAccess};
use super::frames::{self, CATALOG_STREAM, ENVIRONMENT_STREAM, THREAD_STREAM};
use super::window::OutputWindow;
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

mod catalog;
mod catalog_row;
mod catalog_row_resolve;
mod environment;
pub(super) mod first;
mod live;
mod replay;
mod thread;

use catalog::subscribe_catalog;
use environment::subscribe_environment;
use first::FirstQueue;
use live::{
    dispatch_environment_event, dispatch_live_event_with_commands, fill_lag, internal_error,
    log_lagged,
};
use thread::subscribe_thread;

const ERROR_STORE_READ: &str = "the subscription could not read the event log";
const ERROR_EVENT_DECODE: &str = "the subscription could not decode a stored event";
const ERROR_UPDATE_ENCODE: &str = "could not encode a subscription update";
const ERROR_OUTPUT_WINDOW_FULL: &str = "the subscription output window is full";
const ERROR_SNAPSHOT_PART: &str = "could not build the next snapshot part";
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
    pub(super) kind: SubscriptionKind,
    pub(super) event_stream: Option<String>,
    pub(super) stream_text: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SubscriptionKind {
    Catalog,
    Environment,
    Thread,
}

impl SubscriptionKind {
    pub(super) fn stream_name(self) -> &'static str {
        match self {
            Self::Catalog => CATALOG_STREAM,
            Self::Environment => ENVIRONMENT_STREAM,
            Self::Thread => THREAD_STREAM,
        }
    }
}

impl CatalogSubscription {
    pub(super) fn new(id: String, cursor: u64) -> Self {
        Self {
            id,
            cursor,
            first: FirstQueue::new(),
            window: OutputWindow::new(),
            kind: SubscriptionKind::Catalog,
            event_stream: None,
            stream_text: false,
        }
    }

    pub(super) fn new_environment(id: String) -> Self {
        Self {
            id,
            cursor: 0,
            first: FirstQueue::new(),
            window: OutputWindow::new(),
            kind: SubscriptionKind::Environment,
            event_stream: None,
            stream_text: false,
        }
    }

    pub(super) fn new_thread(id: String, cursor: u64, event_stream: String) -> Self {
        Self {
            id,
            cursor,
            first: FirstQueue::new(),
            window: OutputWindow::new(),
            kind: SubscriptionKind::Thread,
            event_stream: Some(event_stream),
            stream_text: false,
        }
    }

    pub(super) fn with_stream_text(mut self, stream_text: bool) -> Self {
        self.stream_text = stream_text;
        self
    }

    pub(super) fn stream_name(&self) -> &'static str {
        self.kind.stream_name()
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
                    return self.fail_subscription(index);
                }
            }
        }
        self.wrap_next_window();
        None
    }

    fn fail_subscription(&mut self, index: usize) -> Option<Envelope> {
        let subscription = self.subscriptions.get(index)?;
        let (id, name) = (subscription.id.clone(), subscription.stream_name());
        self.subscriptions.remove(index);
        self.wrap_next_window();
        let payload = internal_error(ERROR_SNAPSHOT_PART);
        if !queue_error(self, Some(id), name, payload) {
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
    environment_identity: Arc<str>,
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
                Some(command) => {
                    handle_control(&commands, state, command, environment_identity.as_ref()).await
                }
                None => (state, false),
            },
            event = events.recv() => {
                handle_broadcast_event(
                    &commands,
                    state,
                    event,
                    environment_identity.as_ref(),
                )
                .await
            }
        };
        state = next_state;
        if !alive {
            return;
        }
    }
}

async fn handle_broadcast_event(
    commands: &CommandHandle,
    state: StreamState,
    event: Result<LiveEvent, broadcast::error::RecvError>,
    environment_identity: &str,
) -> (StreamState, bool) {
    match event {
        Ok(live) => {
            let (state, alive) =
                dispatch_live_event_with_commands(commands, state, live.clone()).await;
            if !alive {
                return (state, false);
            }
            dispatch_environment_event(commands, state, live, environment_identity).await
        }
        Err(broadcast::error::RecvError::Lagged(skipped)) => {
            log_lagged(skipped);
            fill_lag(commands, state, environment_identity).await
        }
        Err(broadcast::error::RecvError::Closed) => (state, false),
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
    environment_identity: &str,
) -> (StreamState, bool) {
    state.wrap_next_window();
    match command {
        StreamCommand::Subscribe(request) => {
            handle_subscribe(commands, state, request, environment_identity).await
        }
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
    environment_identity: &str,
) -> (StreamState, bool) {
    let plan = match plan_subscription(&request, &state.subscriptions) {
        Ok(plan) => plan,
        Err(payload) => {
            let alive = queue_error(&mut state, request.id, &request.name, payload);
            return (state, alive);
        }
    };
    match plan {
        SubscriptionPlan::Catalog {
            id,
            cursor,
            wait_for_marker,
        } => subscribe_catalog(commands, state, id, cursor, wait_for_marker).await,
        SubscriptionPlan::Environment { id } => {
            subscribe_environment(commands, state, id, environment_identity).await
        }
        SubscriptionPlan::Thread {
            id,
            thread_id,
            cursor,
            stream_text,
            wait_for_marker,
        } => {
            subscribe_thread(
                commands,
                state,
                id,
                thread_id,
                cursor,
                stream_text,
                wait_for_marker,
            )
            .await
        }
    }
}

enum SubscriptionPlan {
    Catalog {
        id: String,
        cursor: Option<u64>,
        wait_for_marker: bool,
    },
    Environment {
        id: String,
    },
    Thread {
        id: String,
        thread_id: String,
        cursor: Option<u64>,
        stream_text: bool,
        wait_for_marker: bool,
    },
}

fn plan_subscription(
    request: &SubscribeRequest,
    subscriptions: &[CatalogSubscription],
) -> Result<SubscriptionPlan, ErrorPayload> {
    let id = require_subscription_id(request)?;
    validate_stream_name(request)?;
    validate_scope(request)?;
    let cursor = parse_subscribe_cursor(&request.payload)?;
    let stream_text = parse_optional_bool(&request.payload, "stream_text")?;
    let wait_for_marker = parse_optional_bool(&request.payload, WAIT_FOR_MARKER_FIELD)?;
    let thread_id = thread_id_for_request(request)?;
    require_unique_id(id, subscriptions)?;
    Ok(build_subscription_plan(
        request,
        id,
        thread_id,
        cursor,
        stream_text,
        wait_for_marker,
    ))
}

fn require_subscription_id(request: &SubscribeRequest) -> Result<&str, ErrorPayload> {
    let Some(id) = request.id.as_deref().filter(|id| !id.is_empty()) else {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is missing",
        ));
    };
    Ok(id)
}

fn validate_stream_name(request: &SubscribeRequest) -> Result<(), ErrorPayload> {
    if !matches!(
        request.name.as_str(),
        CATALOG_STREAM | THREAD_STREAM | ENVIRONMENT_STREAM
    ) {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "unknown subscription stream",
        ));
    }
    Ok(())
}

fn validate_scope(request: &SubscribeRequest) -> Result<(), ErrorPayload> {
    if !request.access.has_scope(SCOPE_STATE_READ) {
        return Err(respond::scope_denied_payload(SCOPE_STATE_READ));
    }
    Ok(())
}

fn thread_id_for_request(request: &SubscribeRequest) -> Result<Option<String>, ErrorPayload> {
    if request.name == THREAD_STREAM {
        Ok(Some(parse_thread_id(&request.payload)?))
    } else {
        Ok(None)
    }
}

fn require_unique_id(id: &str, subscriptions: &[CatalogSubscription]) -> Result<(), ErrorPayload> {
    if subscriptions
        .iter()
        .any(|subscription| subscription.id == id)
    {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is already in use",
        ));
    }
    Ok(())
}

fn build_subscription_plan(
    request: &SubscribeRequest,
    id: &str,
    thread_id: Option<String>,
    cursor: Option<u64>,
    stream_text: bool,
    wait_for_marker: bool,
) -> SubscriptionPlan {
    if let Some(thread_id) = thread_id {
        return SubscriptionPlan::Thread {
            id: id.to_string(),
            thread_id,
            cursor,
            stream_text,
            wait_for_marker,
        };
    }
    if request.name == ENVIRONMENT_STREAM {
        return SubscriptionPlan::Environment { id: id.to_string() };
    }
    SubscriptionPlan::Catalog {
        id: id.to_string(),
        cursor,
        wait_for_marker,
    }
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

fn parse_thread_id(payload: &Value) -> Result<String, ErrorPayload> {
    match payload.get("thread_id") {
        Some(Value::String(thread_id)) if id_within_limit(thread_id) => Ok(thread_id.clone()),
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
mod catalog_replay_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod thread_tests;
