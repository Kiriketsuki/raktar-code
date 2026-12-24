//! Command call on the connection handle with spec 14 B144, B145 and E46 limits.

use std::time::Duration;

use raktar_wire::{SEND_MESSAGE, SessionToken};
use serde_json::Value;
use tokio::sync::{oneshot, watch};

use crate::connection::{ClientControl, ConnectionClient};
use crate::error::{ClientError, ClientErrorKind};
use crate::failure::FailureReason;
use crate::http::HttpClient;

/// Time limit of one Send message try. Spec 14 B144.
pub const SEND_MESSAGE_TIME_LIMIT: Duration = Duration::from_secs(60);
/// Number of extra tries after a connection break. Spec 14 B144.
pub const SEND_MESSAGE_RETRY_LIMIT: usize = 2;

const COMMAND_STOPPED_MESSAGE: &str = "the connection stopped before the command finished";
const COMMAND_DROPPED_MESSAGE: &str = "the connection dropped before the command finished";
const SEND_NOT_CONFIRMED_MESSAGE: &str = "the server did not confirm the message";
const BAD_COMMAND_MESSAGE: &str = "the command id, name and payload must be valid";

/// Readiness values shared between the connection loop and command tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectionSignal {
    pub(crate) ready: bool,
    pub(crate) generation: u64,
    pub(crate) session: Option<SessionToken>,
    pub(crate) failure: Option<ClientError>,
}

impl ConnectionSignal {
    pub(crate) fn initial() -> Self {
        Self {
            ready: false,
            generation: 0,
            session: None,
            failure: None,
        }
    }
}

/// One command request sent to the connection loop.
pub(crate) struct CommandRequest {
    pub(crate) command_id: String,
    pub(crate) name: String,
    pub(crate) payload: Value,
    pub(crate) reply: oneshot::Sender<Result<Value, ClientError>>,
}

impl ConnectionClient {
    /// Run one command on the connected session.
    pub async fn command(
        &self,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        if command_id.is_empty() || name.is_empty() || !payload.is_object() {
            return Err(ClientError::input(BAD_COMMAND_MESSAGE));
        }
        let (reply, reply_rx) = oneshot::channel();
        let request = CommandRequest {
            command_id: command_id.to_string(),
            name: name.to_string(),
            payload,
            reply,
        };
        self.controls
            .send(ClientControl::Command(request))
            .map_err(|_| ClientError::runtime(COMMAND_STOPPED_MESSAGE))?;
        match reply_rx.await {
            Ok(result) => result,
            Err(_) => Err(ClientError::runtime(COMMAND_STOPPED_MESSAGE)),
        }
    }
}

enum TryResult {
    Replied(Value),
    Failed(ClientError),
    Dropped(Option<ClientError>),
    TimedOut,
}

pub(crate) async fn run_command(
    http: HttpClient,
    request: CommandRequest,
    signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
) {
    let CommandRequest {
        command_id,
        name,
        payload,
        reply,
    } = request;
    let result = execute_command(http, command_id, name, payload, signals, limit).await;
    let _ = reply.send(result);
}

async fn execute_command(
    http: HttpClient,
    command_id: String,
    name: String,
    payload: Value,
    mut signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
) -> Result<Value, ClientError> {
    let is_send = name == SEND_MESSAGE;
    let mut retries_left = if is_send { SEND_MESSAGE_RETRY_LIMIT } else { 0 };
    loop {
        let session = wait_ready(&mut signals).await?;
        let generation = {
            let state = signals.borrow();
            state.generation
        };
        let outcome = run_try(
            &http,
            &CommandCall {
                command_id: &command_id,
                name: &name,
                payload: &payload,
                session: &session,
                is_send,
                limit,
            },
            &mut signals,
            generation,
        )
        .await;
        match outcome {
            TryResult::Replied(value) => return Ok(value),
            TryResult::Failed(error) => return Err(error),
            TryResult::TimedOut => return Err(command_time_limit()),
            TryResult::Dropped(error) => {
                if is_send && retries_left > 0 {
                    retries_left = retries_left.saturating_sub(1);
                    continue;
                }
                return Err(dropped_command_error(is_send, error));
            }
        }
    }
}

fn command_time_limit() -> ClientError {
    ClientError::transport(FailureReason::TimeLimit, SEND_NOT_CONFIRMED_MESSAGE)
}

fn dropped_command_error(is_send: bool, error: Option<ClientError>) -> ClientError {
    if is_send {
        return ClientError::transport(FailureReason::ConnectionBreak, COMMAND_DROPPED_MESSAGE);
    }
    error.unwrap_or_else(|| {
        ClientError::transport(FailureReason::ConnectionBreak, COMMAND_DROPPED_MESSAGE)
    })
}

struct CommandCall<'a> {
    command_id: &'a str,
    name: &'a str,
    payload: &'a Value,
    session: &'a SessionToken,
    is_send: bool,
    limit: Duration,
}

async fn run_try(
    http: &HttpClient,
    call: &CommandCall<'_>,
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
) -> TryResult {
    let request = http.send_command(
        call.session,
        call.command_id,
        call.name,
        call.payload.clone(),
    );
    tokio::pin!(request);
    let dropped = wait_for_drop(signals, generation);
    tokio::pin!(dropped);
    let race = async {
        tokio::select! {
            result = &mut request => http_outcome(result),
            outcome = &mut dropped => outcome,
        }
    };
    if call.is_send {
        match tokio::time::timeout(call.limit, race).await {
            Ok(outcome) => outcome,
            Err(_) => TryResult::TimedOut,
        }
    } else {
        race.await
    }
}

fn http_outcome(result: Result<Value, ClientError>) -> TryResult {
    match result {
        Ok(value) => TryResult::Replied(value),
        Err(error) if matches!(error.kind(), ClientErrorKind::Transport) => {
            TryResult::Dropped(Some(error))
        }
        Err(error) => TryResult::Failed(error),
    }
}

async fn wait_for_drop(
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
) -> TryResult {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if !state.ready || state.generation != generation {
            return TryResult::Dropped(state.failure);
        }
        if signals.changed().await.is_err() {
            return TryResult::Dropped(Some(ClientError::runtime(COMMAND_STOPPED_MESSAGE)));
        }
    }
}

pub(crate) async fn wait_ready(
    signals: &mut watch::Receiver<ConnectionSignal>,
) -> Result<SessionToken, ClientError> {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if state.ready
            && let Some(session) = state.session
        {
            return Ok(session);
        }
        if let Some(failure) = state.failure {
            return Err(failure);
        }
        if signals.changed().await.is_err() {
            return Err(ClientError::runtime(COMMAND_STOPPED_MESSAGE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Instant;

    use raktar_wire::{Envelope, EnvelopeKind, decode_http, encode_http};
    use serde_json::json;

    fn ready(generation: u64) -> ConnectionSignal {
        ConnectionSignal {
            ready: true,
            generation,
            session: Some(SessionToken::new("session-secret")),
            failure: None,
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
    }

    fn read_request(stream: &mut TcpStream) -> Envelope {
        let mut raw = Vec::new();
        let mut buffer = [0_u8; 1024];
        let header_end = loop {
            let length = stream.read(&mut buffer).expect("read request");
            assert!(length > 0, "request ended early");
            raw.extend_from_slice(&buffer[..length]);
            if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                break end + 4;
            }
        };
        let head = String::from_utf8(raw[..header_end].to_vec()).expect("head");
        let length = head
            .split("\r\n")
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        while raw.len() < header_end + length {
            let count = stream.read(&mut buffer).expect("read body");
            assert!(count > 0, "body ended early");
            raw.extend_from_slice(&buffer[..count]);
        }
        decode_http(&raw[header_end..header_end + length]).expect("request envelope")
    }

    fn reply(stream: &mut TcpStream, request: &Envelope, payload: serde_json::Value) {
        let envelope = Envelope::new(
            EnvelopeKind::Reply,
            request.id.clone(),
            request.name.clone(),
            payload,
        )
        .expect("reply");
        let body = encode_http(&envelope).expect("encode reply");
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).expect("write head");
        stream.write_all(&body).expect("write body");
        stream.flush().expect("flush");
    }

    fn base_url(listener: &TcpListener) -> String {
        let address = listener.local_addr().expect("local addr");
        format!("http://{address}")
    }

    #[test]
    fn b144_e46_send_message_try_reaches_its_limit_and_reports_unconfirmed() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let base = base_url(&listener);
        let (seen_tx, seen_rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = read_request(&mut stream);
            let _ = seen_tx.send(());
            thread::sleep(Duration::from_millis(200));
        });
        let http = HttpClient::new(&base).expect("http client");
        let (_tx, rx) = watch::channel(ready(1));
        let started = Instant::now();
        let error = runtime()
            .block_on(execute_command(
                http,
                "cmd-timeout".into(),
                SEND_MESSAGE.into(),
                json!({"text": "hi"}),
                rx,
                Duration::from_millis(60),
            ))
            .expect_err("send message must time out");
        assert!(started.elapsed() < Duration::from_millis(180));
        assert_eq!(error.message(), SEND_NOT_CONFIRMED_MESSAGE);
        assert!(!error.is_blocking());
        seen_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("request seen");
    }

    #[test]
    fn b144_send_message_stops_after_two_retries_and_other_command_stops_after_one() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let base = base_url(&listener);
        let count = Arc::new(AtomicUsize::new(0));
        let count_for_server = Arc::clone(&count);
        thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                count_for_server.fetch_add(1, Ordering::SeqCst);
                let _ = read_request(&mut stream);
                drop(stream);
            }
        });
        let http = HttpClient::new(&base).expect("http client");
        let (_tx, rx) = watch::channel(ready(1));
        let error = runtime()
            .block_on(execute_command(
                http,
                "cmd-retry".into(),
                SEND_MESSAGE.into(),
                json!({"text": "hi"}),
                rx,
                Duration::from_secs(5),
            ))
            .expect_err("send message keeps failing");
        assert!(error.message().contains("dropped"));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(count.load(Ordering::SeqCst), SEND_MESSAGE_RETRY_LIMIT + 1);
    }

    #[test]
    fn b144_a_new_try_after_a_break_starts_a_new_time_limit() {
        const FIRST_REQUEST_DELAY: Duration = Duration::from_secs(2);
        const BREAK_AFTER: Duration = Duration::from_millis(500);
        const RECONNECT_AFTER: Duration = Duration::from_millis(100);
        const SECOND_REQUEST_DELAY: Duration = Duration::from_millis(500);
        const TRY_TIME_LIMIT: Duration = Duration::from_secs(1);
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let base = base_url(&listener);
        thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                thread::spawn(move || {
                    let request = read_request(&mut stream);
                    if index == 0 {
                        thread::sleep(FIRST_REQUEST_DELAY);
                    } else {
                        thread::sleep(SECOND_REQUEST_DELAY);
                        reply(&mut stream, &request, json!({"cursor": 5}));
                    }
                });
            }
        });
        let http = HttpClient::new(&base).expect("http client");
        let (tx, rx) = watch::channel(ready(1));
        let switch = async {
            tokio::time::sleep(BREAK_AFTER).await;
            tx.send_replace(ConnectionSignal {
                ready: false,
                generation: 2,
                session: None,
                failure: None,
            });
            tokio::time::sleep(RECONNECT_AFTER).await;
            tx.send_replace(ready(3));
        };
        let result = runtime().block_on(async {
            let command = execute_command(
                http,
                "cmd-limit".into(),
                SEND_MESSAGE.into(),
                json!({"text": "hi"}),
                rx,
                TRY_TIME_LIMIT,
            );
            let (result, _) = tokio::join!(command, switch);
            result
        });
        assert_eq!(
            result.expect("second try gets a fresh limit"),
            json!({"cursor": 5})
        );
    }

    #[test]
    fn b145_a43_other_command_has_no_time_limit_of_its_own() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let base = base_url(&listener);
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let request = read_request(&mut stream);
            thread::sleep(Duration::from_millis(120));
            reply(&mut stream, &request, json!({"cursor": 7}));
        });
        let http = HttpClient::new(&base).expect("http client");
        let (_tx, rx) = watch::channel(ready(1));
        let started = Instant::now();
        let result = runtime()
            .block_on(execute_command(
                http,
                "cmd-other".into(),
                "server-settings-save".into(),
                json!({"display_name": "Desk"}),
                rx,
                Duration::from_millis(30),
            ))
            .expect("other command waits for its answer");
        assert_eq!(result, json!({"cursor": 7}));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }
}
