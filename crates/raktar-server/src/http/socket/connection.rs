//! Socket connection task, inbound frame handling and session close checks.

use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorPayload, ErrorTag, MAX_SOCKET_FRAME_BYTES, WireFailure,
    decode_socket,
};
use tokio::sync::{mpsc, oneshot};

use super::super::session::{SessionAccess, SocketAccess};
use super::super::state::HttpState;
use super::frames::{self, SOCKET_NAME, SOCKET_OUTBOUND_CAPACITY, STREAM_COMMAND_CAPACITY};
use super::stream::{self, StreamCommand, SubscribeRequest};
use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;

const SESSION_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const UNSUPPORTED_KIND_MESSAGE: &str = "the socket frame kind is not supported";
const BINARY_FRAME_MESSAGE: &str = "socket frames must be text";

pub(super) async fn run_socket(
    mut socket: WebSocket,
    state: HttpState,
    commands: CommandHandle,
    binding: SocketAccess,
) {
    let SocketAccess {
        id,
        generation,
        access,
        close,
    } = binding;
    let (outbound_tx, outbound_rx) = mpsc::channel(SOCKET_OUTBOUND_CAPACITY);
    let (control_tx, control_rx) = mpsc::channel(STREAM_COMMAND_CAPACITY);
    let events = commands.subscribe();
    let stream_task = tokio::spawn(stream::run_stream_task(
        commands,
        events,
        control_rx,
        outbound_tx,
    ));
    connection_loop(
        &mut socket,
        &state,
        generation,
        &access,
        close,
        &control_tx,
        outbound_rx,
    )
    .await;
    drop(control_tx);
    state.sessions.release_socket(id).await;
    if stream_task.await.is_err() {
        tracing::warn!(
            component = COMPONENT,
            event = "stream_task_join_failed",
            message = "socket stream task did not exit cleanly"
        );
    }
}

async fn connection_loop(
    socket: &mut WebSocket,
    state: &HttpState,
    generation: u64,
    access: &SessionAccess,
    mut close: oneshot::Receiver<()>,
    control: &mpsc::Sender<StreamCommand>,
    mut outbound: mpsc::Receiver<Envelope>,
) {
    let mut ticker = tokio::time::interval(SESSION_CHECK_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let keep_open = tokio::select! {
            _ = &mut close => false,
            _ = ticker.tick() => session_is_current(state, generation).await,
            incoming = socket.recv() => handle_incoming(incoming, socket, access, control).await,
            outgoing = outbound.recv() => send_outbound(socket, outgoing).await,
        };
        if !keep_open {
            break;
        }
    }
}

async fn session_is_current(state: &HttpState, generation: u64) -> bool {
    match state.clock.now() {
        Ok(now) => {
            state
                .sessions
                .binding_is_current(generation, now.unix_seconds)
                .await
        }
        Err(error) => {
            tracing::error!(
                component = COMPONENT,
                event = "socket_clock_failed",
                error_tag = error.tag(),
                message = error.message()
            );
            false
        }
    }
}

async fn handle_incoming(
    incoming: Option<Result<Message, axum::Error>>,
    socket: &mut WebSocket,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> bool {
    match incoming {
        None => false,
        Some(Ok(message)) => handle_message(message, socket, access, control).await,
        Some(Err(_)) => {
            tracing::debug!(
                component = COMPONENT,
                event = "socket_read_failed",
                message = "socket frame read failed"
            );
            false
        }
    }
}

async fn handle_message(
    message: Message,
    socket: &mut WebSocket,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> bool {
    match message {
        Message::Text(text) => handle_text(text.as_str(), socket, access, control).await,
        Message::Binary(bytes) => {
            let payload = if bytes.len() > MAX_SOCKET_FRAME_BYTES {
                WireFailure::TooLarge.error_payload()
            } else {
                ErrorPayload::new(ErrorTag::InvalidRequest, BINARY_FRAME_MESSAGE)
            };
            send_frame_error(socket, payload).await;
            false
        }
        Message::Close(_) => false,
        Message::Ping(_) | Message::Pong(_) => true,
    }
}

async fn handle_text(
    text: &str,
    socket: &mut WebSocket,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> bool {
    if text.len() > MAX_SOCKET_FRAME_BYTES {
        send_frame_error(socket, WireFailure::TooLarge.error_payload()).await;
        return false;
    }
    let envelope = match decode_socket(text.as_bytes()) {
        Ok(envelope) => envelope,
        Err(failure) => {
            send_frame_error(socket, failure.error_payload()).await;
            return false;
        }
    };
    match envelope.kind {
        EnvelopeKind::Subscribe => forward_subscribe(envelope, access, control).await,
        EnvelopeKind::Unsubscribe => forward_unsubscribe(envelope, control).await,
        _ => {
            let payload = ErrorPayload::new(ErrorTag::InvalidRequest, UNSUPPORTED_KIND_MESSAGE);
            send_error_direct(socket, envelope.id, &envelope.name, payload).await
        }
    }
}

async fn forward_subscribe(
    envelope: Envelope,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> bool {
    let request = SubscribeRequest {
        id: envelope.id,
        name: envelope.name,
        payload: envelope.payload,
        access: access.clone(),
    };
    control
        .send(StreamCommand::Subscribe(request))
        .await
        .is_ok()
}

async fn forward_unsubscribe(envelope: Envelope, control: &mpsc::Sender<StreamCommand>) -> bool {
    control
        .send(StreamCommand::Unsubscribe { id: envelope.id })
        .await
        .is_ok()
}

async fn send_frame_error(socket: &mut WebSocket, payload: ErrorPayload) {
    if !send_error_direct(socket, None, SOCKET_NAME, payload).await {
        tracing::debug!(
            component = COMPONENT,
            event = "socket_error_frame_dropped",
            message = "socket error frame could not be sent"
        );
    }
}

async fn send_error_direct(
    socket: &mut WebSocket,
    id: Option<String>,
    name: &str,
    payload: ErrorPayload,
) -> bool {
    let Some(frame) = frames::error_frame(id, name, &payload) else {
        tracing::error!(
            component = COMPONENT,
            event = "socket_error_encode_failed",
            error_tag = "internal-error",
            message = "could not encode an error frame"
        );
        return false;
    };
    send_envelope(socket, &frame).await
}

async fn send_envelope(socket: &mut WebSocket, envelope: &Envelope) -> bool {
    match frames::encode_message(envelope) {
        Ok(message) => match socket.send(message).await {
            Ok(()) => true,
            Err(_) => {
                tracing::debug!(
                    component = COMPONENT,
                    event = "socket_send_failed",
                    message = "socket frame could not be sent"
                );
                false
            }
        },
        Err(failure) => {
            tracing::error!(
                component = COMPONENT,
                event = "socket_frame_encode_failed",
                error_tag = failure.tag().as_str(),
                message = failure.message()
            );
            false
        }
    }
}

async fn send_outbound(socket: &mut WebSocket, outgoing: Option<Envelope>) -> bool {
    let Some(envelope) = outgoing else {
        return false;
    };
    send_envelope(socket, &envelope).await
}
