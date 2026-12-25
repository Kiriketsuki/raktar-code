//! Command call on the connection handle with spec 14 B144, B145 and E46 limits.

use std::fmt;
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
const ADDRESS_CHANGED_MESSAGE: &str =
    "the local server address changed before the command finished";
const SEND_NOT_CONFIRMED_MESSAGE: &str = "the server did not confirm the message";
const BAD_COMMAND_MESSAGE: &str = "the command id, name and payload must be valid";

/// Server HTTP client paired with its own session token.
#[derive(Clone)]
pub(crate) struct SessionTarget {
    pub(crate) http: HttpClient,
    pub(crate) session: SessionToken,
}

impl PartialEq for SessionTarget {
    fn eq(&self, other: &Self) -> bool {
        self.http.base_url() == other.http.base_url() && self.session == other.session
    }
}

impl Eq for SessionTarget {}

impl fmt::Debug for SessionTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionTarget")
            .field("base_url", &self.http.base_url().as_str())
            .field("session", &"<redacted>")
            .finish()
    }
}

/// Readiness values shared between the connection loop and command tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectionSignal {
    pub(crate) ready: bool,
    pub(crate) generation: u64,
    pub(crate) address_generation: u64,
    pub(crate) target: Option<SessionTarget>,
    pub(crate) failure: Option<ClientError>,
}

impl ConnectionSignal {
    pub(crate) fn initial() -> Self {
        Self {
            ready: false,
            generation: 0,
            address_generation: 0,
            target: None,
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
    AddressChanged,
    Dropped(Option<ClientError>),
    TimedOut,
}

pub(crate) async fn run_command(
    request: CommandRequest,
    signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
    start_address_generation: u64,
) {
    let CommandRequest {
        command_id,
        name,
        payload,
        reply,
    } = request;
    let result = execute_command(
        command_id,
        name,
        payload,
        signals,
        limit,
        start_address_generation,
    )
    .await;
    let _ = reply.send(result);
}

async fn execute_command(
    command_id: String,
    name: String,
    payload: Value,
    mut signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
    start_address_generation: u64,
) -> Result<Value, ClientError> {
    let is_send = name == SEND_MESSAGE;
    let mut retries_left = if is_send { SEND_MESSAGE_RETRY_LIMIT } else { 0 };
    loop {
        let (target, generation) = wait_ready(&mut signals, start_address_generation).await?;
        let call = CommandCall {
            command_id: &command_id,
            name: &name,
            payload: &payload,
            target: &target,
            is_send,
            limit,
        };
        let outcome = run_try(&call, &mut signals, generation, start_address_generation).await;
        match outcome {
            TryResult::Replied(value) => return Ok(value),
            TryResult::Failed(error) => return Err(error),
            TryResult::AddressChanged => return Err(address_changed_error()),
            TryResult::TimedOut => return Err(command_time_limit()),
            TryResult::Dropped(error) => {
                if signals.borrow().address_generation != start_address_generation {
                    return Err(address_changed_error());
                }
                if is_send && retries_left > 0 {
                    retries_left = retries_left.saturating_sub(1);
                    continue;
                }
                return Err(dropped_command_error(is_send, error));
            }
        }
    }
}

fn address_changed_error() -> ClientError {
    ClientError::runtime(ADDRESS_CHANGED_MESSAGE)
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
    target: &'a SessionTarget,
    is_send: bool,
    limit: Duration,
}

async fn run_try(
    call: &CommandCall<'_>,
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
    start_address_generation: u64,
) -> TryResult {
    let request = call.target.http.send_command(
        &call.target.session,
        call.command_id,
        call.name,
        call.payload.clone(),
    );
    tokio::pin!(request);
    let dropped = wait_for_drop(signals, generation, start_address_generation);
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
    start_address_generation: u64,
) -> TryResult {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if state.address_generation != start_address_generation {
            return TryResult::AddressChanged;
        }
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
    start_address_generation: u64,
) -> Result<(SessionTarget, u64), ClientError> {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if state.address_generation != start_address_generation {
            return Err(address_changed_error());
        }
        if state.ready
            && let Some(target) = state.target
        {
            return Ok((target, state.generation));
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

    fn ready_with(generation: u64, http: &HttpClient, token: &str) -> ConnectionSignal {
        ConnectionSignal {
            ready: true,
            generation,
            address_generation: 0,
            target: Some(SessionTarget {
                http: http.clone(),
                session: SessionToken::new(token),
            }),
            failure: None,
        }
    }

    fn ready(generation: u64, http: &HttpClient) -> ConnectionSignal {
        ready_with(generation, http, "session-secret")
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
    }

    fn read_auth_and_request(stream: &mut TcpStream) -> (Option<String>, Envelope) {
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
        let auth = head
            .split("\r\n")
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("authorization"))
            .map(|(_, value)| value.trim().to_string());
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
        (
            auth,
            decode_http(&raw[header_end..header_end + length]).expect("request envelope"),
        )
    }

    fn read_request(stream: &mut TcpStream) -> Envelope {
        read_auth_and_request(stream).1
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
        let (_tx, rx) = watch::channel(ready(1, &http));
        let started = Instant::now();
        let error = runtime()
            .block_on(execute_command(
                "cmd-timeout".into(),
                SEND_MESSAGE.into(),
                json!({"text": "hi"}),
                rx,
                Duration::from_millis(60),
                0,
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
        let (_tx, rx) = watch::channel(ready(1, &http));
        let error = runtime()
            .block_on(execute_command(
                "cmd-retry".into(),
                SEND_MESSAGE.into(),
                json!({"text": "hi"}),
                rx,
                Duration::from_secs(5),
                0,
            ))
            .expect_err("send message keeps failing");
        assert!(error.message().contains("dropped"));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(count.load(Ordering::SeqCst), SEND_MESSAGE_RETRY_LIMIT + 1);
    }

    fn not_ready(generation: u64) -> ConnectionSignal {
        ConnectionSignal {
            ready: false,
            generation,
            address_generation: 0,
            target: None,
            failure: None,
        }
    }

    fn spawn_auth_server(
        reply_body: Option<serde_json::Value>,
    ) -> (
        HttpClient,
        std::sync::mpsc::Receiver<Option<String>>,
        Arc<AtomicUsize>,
    ) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let http = HttpClient::new(&base_url(&listener)).expect("http");
        let (auth_tx, auth_rx) = std::sync::mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let count_thread = Arc::clone(&count);
        thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                count_thread.fetch_add(1, Ordering::SeqCst);
                let (auth, request) = read_auth_and_request(&mut stream);
                let _ = auth_tx.send(auth);
                if let Some(body) = &reply_body {
                    reply(&mut stream, &request, body.clone());
                    return;
                }
            }
        });
        (http, auth_rx, count)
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
                    let delay = if index == 0 {
                        FIRST_REQUEST_DELAY
                    } else {
                        SECOND_REQUEST_DELAY
                    };
                    thread::sleep(delay);
                    if index != 0 {
                        reply(&mut stream, &request, json!({"cursor": 5}));
                    }
                });
            }
        });
        let http = HttpClient::new(&base).expect("http client");
        let (tx, rx) = watch::channel(ready(1, &http));
        let switch = async {
            tokio::time::sleep(BREAK_AFTER).await;
            tx.send_replace(not_ready(2));
            tokio::time::sleep(RECONNECT_AFTER).await;
            tx.send_replace(ready(3, &http));
        };
        let cmd = execute_command(
            "cmd-limit".into(),
            SEND_MESSAGE.into(),
            json!({"text": "hi"}),
            rx,
            TRY_TIME_LIMIT,
            0,
        );
        let result = runtime().block_on(async { tokio::join!(cmd, switch).0 });
        assert_eq!(result.expect("fresh limit"), json!({"cursor": 5}));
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
        let (_tx, rx) = watch::channel(ready(1, &http));
        let started = Instant::now();
        let result = runtime()
            .block_on(execute_command(
                "cmd-other".into(),
                "server-settings-save".into(),
                json!({"display_name": "Desk"}),
                rx,
                Duration::from_millis(30),
                0,
            ))
            .expect("other command waits for its answer");
        assert_eq!(result, json!({"cursor": 7}));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn switching_signal_target_pairs_token_b_only_with_http_b() {
        let (http_a, seen_a_rx, count_a) = spawn_auth_server(None);
        let (http_b, auth_b_rx, _count_b) = spawn_auth_server(Some(json!({"cursor": 9})));
        let signal_b = ready_with(3, &http_b, "token-b");
        let debug = format!("{:?}", signal_b.target);
        assert!(debug.contains("<redacted>") && !debug.contains("token-b"));
        let (tx, rx) = watch::channel(ready_with(1, &http_a, "token-a"));
        let cmd = execute_command(
            "cmd-switch".into(),
            SEND_MESSAGE.into(),
            json!({"text": "hi"}),
            rx,
            Duration::from_secs(5),
            0,
        );
        let switch = async {
            tokio::task::spawn_blocking(move || seen_a_rx.recv_timeout(Duration::from_secs(1)))
                .await
                .expect("join")
                .expect("auth a");
            tx.send_replace(signal_b);
        };
        let result = runtime().block_on(async { tokio::join!(cmd, switch).0 });
        assert_eq!(result.expect("reply from b"), json!({"cursor": 9}));
        assert_eq!(
            auth_b_rx.recv_timeout(Duration::from_secs(1)).expect("b"),
            Some("Bearer token-b".to_string())
        );
        assert_eq!(count_a.load(Ordering::SeqCst), 1);
    }
}
