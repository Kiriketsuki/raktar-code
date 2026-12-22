//! Socket connection task with concurrent read, write and session watch.

use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorPayload, ErrorTag, MAX_SOCKET_FRAME_BYTES, SOCKET_LABEL,
    WireFailure, decode_socket,
};
use tokio::sync::{mpsc, oneshot};

use super::super::session::{SessionAccess, SocketAccess};
use super::super::state::HttpState;
use super::frames::{self, FRAME_REQUEST_CAPACITY, STREAM_COMMAND_CAPACITY};
use super::stream::{self, StreamCommand, SubscribeRequest};
use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;

const SESSION_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const CLOSE_FRAME_WAIT: Duration = Duration::from_millis(250);
const BINARY_FRAME_MESSAGE: &str = "socket frames must be text";

type SocketSender = SplitSink<WebSocket, Message>;
type SocketReceiver = SplitStream<WebSocket>;
type FrameRequests = mpsc::Sender<oneshot::Sender<Envelope>>;

enum SocketEnd {
    Closed,
    ProtocolError(ErrorPayload),
}

enum ReadStep {
    Continue,
    End(SocketEnd),
}

struct ConnectionContext<'a> {
    state: &'a HttpState,
    generation: u64,
    access: &'a SessionAccess,
}

pub(super) async fn run_socket(
    socket: WebSocket,
    state: HttpState,
    commands: CommandHandle,
    binding: SocketAccess,
) {
    let SocketAccess {
        generation,
        access,
        close,
        binding: binding_guard,
    } = binding;
    let (control_tx, control_rx) = mpsc::channel(STREAM_COMMAND_CAPACITY);
    let (frame_tx, frame_rx) = mpsc::channel(FRAME_REQUEST_CAPACITY);
    let events = commands.subscribe();
    let stream_task = tokio::spawn(stream::run_stream_task(
        commands, events, control_rx, frame_rx,
    ));
    let context = ConnectionContext {
        state: &state,
        generation,
        access: &access,
    };
    connection_loop(socket, &context, close, &control_tx, frame_tx).await;
    drop(control_tx);
    drop(binding_guard);
    if stream_task.await.is_err() {
        tracing::warn!(
            component = COMPONENT,
            event = "stream_task_join_failed",
            message = "socket stream task did not exit cleanly"
        );
    }
}

async fn connection_loop(
    socket: WebSocket,
    context: &ConnectionContext<'_>,
    close: oneshot::Receiver<()>,
    control: &mpsc::Sender<StreamCommand>,
    frame_requests: FrameRequests,
) {
    let (mut sender, mut receiver) = socket.split();
    let end = tokio::select! {
        end = read_loop(&mut receiver, context.access, control) => end,
        _ = write_loop(&mut sender, frame_requests) => SocketEnd::Closed,
        _ = watch_loop(close, context.state, context.generation) => SocketEnd::Closed,
    };
    finish_socket(&mut sender, &mut receiver, end).await;
}

async fn finish_socket(sender: &mut SocketSender, receiver: &mut SocketReceiver, end: SocketEnd) {
    let SocketEnd::ProtocolError(payload) = end else {
        return;
    };
    send_frame_error(sender, payload).await;
    close_with_peer(sender, receiver).await;
}

async fn close_with_peer(sender: &mut SocketSender, receiver: &mut SocketReceiver) {
    if sender.send(Message::Close(None)).await.is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "socket_close_send_failed",
            message = "socket close frame could not be sent"
        );
    }
    if tokio::time::timeout(CLOSE_FRAME_WAIT, wait_peer_close(receiver))
        .await
        .is_err()
    {
        tracing::debug!(
            component = COMPONENT,
            event = "socket_close_wait_timed_out",
            message = "socket peer did not close in time"
        );
    }
}

async fn wait_peer_close(receiver: &mut SocketReceiver) {
    while let Some(message) = receiver.next().await {
        match message {
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

async fn read_loop(
    receiver: &mut SocketReceiver,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> SocketEnd {
    loop {
        let Some(incoming) = receiver.next().await else {
            return SocketEnd::Closed;
        };
        let message = match incoming {
            Ok(message) => message,
            Err(_) => {
                tracing::debug!(
                    component = COMPONENT,
                    event = "socket_read_failed",
                    message = "socket frame read failed"
                );
                return SocketEnd::Closed;
            }
        };
        match handle_message(message, access, control).await {
            ReadStep::Continue => {}
            ReadStep::End(end) => return end,
        }
    }
}

async fn write_loop(sender: &mut SocketSender, mut frame_requests: FrameRequests) {
    while let Some(envelope) = request_envelope(&mut frame_requests).await {
        if !send_envelope(sender, &envelope).await {
            return;
        }
    }
}

async fn request_envelope(frame_requests: &mut FrameRequests) -> Option<Envelope> {
    let (reply_tx, reply_rx) = oneshot::channel();
    if frame_requests.send(reply_tx).await.is_err() {
        return None;
    }
    reply_rx.await.ok()
}

async fn watch_loop(mut close: oneshot::Receiver<()>, state: &HttpState, generation: u64) {
    let mut ticker = tokio::time::interval(SESSION_CHECK_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = &mut close => return,
            _ = ticker.tick() => {
                if !session_is_current(state, generation).await {
                    return;
                }
            }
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

async fn handle_message(
    message: Message,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    match message {
        Message::Text(text) => handle_text(text.as_str(), access, control).await,
        Message::Binary(bytes) => {
            let payload = if bytes.len() > MAX_SOCKET_FRAME_BYTES {
                WireFailure::TooLarge.error_payload()
            } else {
                ErrorPayload::new(ErrorTag::InvalidRequest, BINARY_FRAME_MESSAGE)
            };
            ReadStep::End(SocketEnd::ProtocolError(payload))
        }
        Message::Close(_) => ReadStep::End(SocketEnd::Closed),
        Message::Ping(_) | Message::Pong(_) => ReadStep::Continue,
    }
}

async fn handle_text(
    text: &str,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    if text.len() > MAX_SOCKET_FRAME_BYTES {
        return ReadStep::End(SocketEnd::ProtocolError(
            WireFailure::TooLarge.error_payload(),
        ));
    }
    let envelope = match decode_socket(text.as_bytes()) {
        Ok(envelope) => envelope,
        Err(failure) => {
            return ReadStep::End(SocketEnd::ProtocolError(failure.error_payload()));
        }
    };
    match envelope.kind {
        EnvelopeKind::Subscribe => forward_subscribe(envelope, access, control).await,
        EnvelopeKind::Unsubscribe => forward_unsubscribe(envelope, control).await,
        _ => forward_unsupported(envelope, control).await,
    }
}

async fn forward_subscribe(
    envelope: Envelope,
    access: &SessionAccess,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    let request = SubscribeRequest {
        id: envelope.id,
        name: envelope.name,
        payload: envelope.payload,
        access: access.clone(),
    };
    forward_control(control, StreamCommand::Subscribe(request)).await
}

async fn forward_unsubscribe(
    envelope: Envelope,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    forward_control(control, StreamCommand::Unsubscribe { id: envelope.id }).await
}

async fn forward_unsupported(
    envelope: Envelope,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    forward_control(
        control,
        StreamCommand::UnsupportedKind {
            id: envelope.id,
            name: envelope.name,
        },
    )
    .await
}

async fn forward_control(
    control: &mpsc::Sender<StreamCommand>,
    command: StreamCommand,
) -> ReadStep {
    if control.send(command).await.is_ok() {
        ReadStep::Continue
    } else {
        ReadStep::End(SocketEnd::Closed)
    }
}

async fn send_frame_error(sender: &mut SocketSender, payload: ErrorPayload) {
    if !send_error_direct(sender, None, SOCKET_LABEL, payload).await {
        tracing::debug!(
            component = COMPONENT,
            event = "socket_error_frame_dropped",
            message = "socket error frame could not be sent"
        );
    }
}

async fn send_error_direct(
    sender: &mut SocketSender,
    id: Option<String>,
    name: &str,
    payload: ErrorPayload,
) -> bool {
    let Some(frame) = stream::error_frame(id, name, &payload) else {
        return false;
    };
    send_envelope(sender, &frame).await
}

async fn send_envelope(sender: &mut SocketSender, envelope: &Envelope) -> bool {
    match frames::encode_message(envelope) {
        Ok(message) => match sender.send(message).await {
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
