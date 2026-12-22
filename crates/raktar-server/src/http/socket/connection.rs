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
use tokio::time::Instant;

use super::super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::super::session::{SessionAccess, SocketAccess};
use super::super::state::HttpState;
use super::SocketTiming;
use super::frames::{self, FRAME_REQUEST_CAPACITY, STREAM_COMMAND_CAPACITY};
use super::stream::{self, StreamCommand, SubscribeRequest};
use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;

const SESSION_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const CLOSE_FRAME_WAIT: Duration = Duration::from_millis(250);
const WRITE_NOTICE_CAPACITY: usize = 1;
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

enum WriteStep {
    Notice(Option<()>),
    Frame(Option<Envelope>),
    KeepAlive,
}

struct ConnectionWriters {
    control: mpsc::Sender<StreamCommand>,
    frame_requests: FrameRequests,
    write_notices_tx: mpsc::Sender<()>,
    write_notices_rx: mpsc::Receiver<()>,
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
    let (write_notices_tx, write_notices_rx) = mpsc::channel(WRITE_NOTICE_CAPACITY);
    let events = commands.subscribe();
    let environment_identity = state.environment_identity.clone();
    let stream_task = tokio::spawn(stream::run_stream_task(
        commands,
        events,
        control_rx,
        frame_rx,
        environment_identity,
    ));
    let context = ConnectionContext {
        state: &state,
        generation,
        access: &access,
    };
    let writers = ConnectionWriters {
        control: control_tx.clone(),
        frame_requests: frame_tx,
        write_notices_tx,
        write_notices_rx,
    };
    connection_loop(socket, &context, close, writers, state.socket_timing).await;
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
    writers: ConnectionWriters,
    timing: SocketTiming,
) {
    let ConnectionWriters {
        control,
        frame_requests,
        write_notices_tx,
        write_notices_rx,
    } = writers;
    let (mut sender, mut receiver) = socket.split();
    let end = tokio::select! {
        end = read_loop(&mut receiver, context.access, &control, &write_notices_tx) => end,
        _ = write_loop(&mut sender, frame_requests, write_notices_rx, timing) => SocketEnd::Closed,
        _ = watch_loop(close, context.state, context.generation) => SocketEnd::Closed,
    };
    drop(control);
    drop(write_notices_tx);
    finish_socket(&mut sender, &mut receiver, end, timing).await;
}

async fn finish_socket(
    sender: &mut SocketSender,
    receiver: &mut SocketReceiver,
    end: SocketEnd,
    timing: SocketTiming,
) {
    let SocketEnd::ProtocolError(payload) = end else {
        return;
    };
    if tokio::time::timeout(
        timing.finish_limit,
        finish_protocol_error(sender, receiver, payload),
    )
    .await
    .is_err()
    {
        tracing::debug!(
            component = COMPONENT,
            event = "socket_finish_limited",
            message = "socket finish path reached its time limit"
        );
    }
}

async fn finish_protocol_error(
    sender: &mut SocketSender,
    receiver: &mut SocketReceiver,
    payload: ErrorPayload,
) {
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
    write_notices: &mpsc::Sender<()>,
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
        match handle_message(message, access, control, write_notices).await {
            ReadStep::Continue => {}
            ReadStep::End(end) => return end,
        }
    }
}

async fn write_loop(
    sender: &mut SocketSender,
    frame_requests: FrameRequests,
    mut write_notices: mpsc::Receiver<()>,
    timing: SocketTiming,
) {
    let mut pending: Option<oneshot::Receiver<Envelope>> = None;
    let mut last_write = Instant::now();
    let mut notice_open = true;
    loop {
        if pending.is_none() {
            let (reply_tx, reply_rx) = oneshot::channel();
            if frame_requests.send(reply_tx).await.is_err() {
                return;
            }
            pending = Some(reply_rx);
        }
        let Some(keep_alive_at) = last_write.checked_add(timing.keep_alive) else {
            return;
        };
        let step =
            wait_for_write_step(&mut pending, &mut write_notices, notice_open, keep_alive_at).await;
        match step {
            WriteStep::Notice(Some(())) => last_write = Instant::now(),
            WriteStep::Notice(None) => notice_open = false,
            WriteStep::Frame(Some(envelope)) => {
                pending = None;
                if !send_envelope(sender, &envelope).await {
                    return;
                }
                last_write = Instant::now();
            }
            WriteStep::Frame(None) => return,
            WriteStep::KeepAlive => {
                if !send_message(sender, Message::Ping(Vec::new().into())).await {
                    return;
                }
                last_write = Instant::now();
            }
        }
    }
}

async fn wait_for_write_step(
    pending: &mut Option<oneshot::Receiver<Envelope>>,
    write_notices: &mut mpsc::Receiver<()>,
    notice_open: bool,
    keep_alive_at: Instant,
) -> WriteStep {
    let reply_future = async {
        match pending.as_mut() {
            Some(reply) => reply.await.ok(),
            None => std::future::pending().await,
        }
    };
    let notice_future = async {
        if notice_open {
            write_notices.recv().await
        } else {
            std::future::pending().await
        }
    };
    tokio::select! {
        biased;
        envelope = reply_future => WriteStep::Frame(envelope),
        notice = notice_future => WriteStep::Notice(notice),
        _ = tokio::time::sleep_until(keep_alive_at) => WriteStep::KeepAlive,
    }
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
    write_notices: &mpsc::Sender<()>,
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
        Message::Ping(_) => {
            // The socket layer queues the pong on read and flushes it on the next read.
            // The notice resets the server write timer for that pong.
            // One pending notice is enough because it only resets the keep-alive timer.
            // A full channel is fine because a notice already waits.
            match write_notices.try_send(()) {
                Ok(()) | Err(mpsc::error::TrySendError::Full(())) => ReadStep::Continue,
                Err(mpsc::error::TrySendError::Closed(())) => ReadStep::End(SocketEnd::Closed),
            }
        }
        Message::Pong(_) => ReadStep::Continue,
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
    if envelope
        .id
        .as_deref()
        .is_some_and(|id| !id_within_limit(id))
    {
        return forward_rejected_frame(envelope, control).await;
    }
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

async fn forward_rejected_frame(
    envelope: Envelope,
    control: &mpsc::Sender<StreamCommand>,
) -> ReadStep {
    let payload = ErrorPayload::new(ErrorTag::InvalidRequest, ID_TOO_LONG_MESSAGE);
    forward_control(
        control,
        StreamCommand::RejectedFrame {
            id: envelope.id,
            name: envelope.name,
            payload,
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
        Ok(message) => send_message(sender, message).await,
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

async fn send_message(sender: &mut SocketSender, message: Message) -> bool {
    match sender.send(message).await {
        Ok(()) => true,
        Err(_) => {
            tracing::debug!(
                component = COMPONENT,
                event = "socket_send_failed",
                message = "socket frame could not be sent"
            );
            false
        }
    }
}
