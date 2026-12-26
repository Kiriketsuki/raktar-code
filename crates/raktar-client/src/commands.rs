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
const IDENTITY_MISMATCH_MESSAGE: &str = "environment mismatch";
const SEND_NOT_CONFIRMED_MESSAGE: &str = "the server did not confirm the message";
const BAD_COMMAND_MESSAGE: &str = "the command id, name and payload must be valid";

/// Server HTTP client paired with its own session token and verified identity.
#[derive(Clone)]
pub(crate) struct SessionTarget {
    pub(crate) http: HttpClient,
    pub(crate) session: SessionToken,
    pub(crate) identity: String,
}

impl PartialEq for SessionTarget {
    fn eq(&self, other: &Self) -> bool {
        self.http.base_url() == other.http.base_url()
            && self.session == other.session
            && self.identity == other.identity
    }
}

impl Eq for SessionTarget {}

impl fmt::Debug for SessionTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionTarget")
            .field("base_url", &self.http.base_url().as_str())
            .field("identity", &self.identity)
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
    pub(crate) address_unconfirmed: bool,
    pub(crate) target: Option<SessionTarget>,
    pub(crate) attempt_failure: Option<ClientError>,
    pub(crate) failure: Option<ClientError>,
}

impl ConnectionSignal {
    pub(crate) fn initial() -> Self {
        Self {
            ready: false,
            generation: 0,
            address_generation: 0,
            address_unconfirmed: false,
            target: None,
            attempt_failure: None,
            failure: None,
        }
    }
}

/// One command request sent to the connection loop.
pub(crate) struct CommandRequest {
    pub(crate) expected_identity: Option<String>,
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
        self.command_with_identity(None, command_id, name, payload)
            .await
    }

    pub(crate) async fn command_with_identity(
        &self,
        expected_identity: Option<String>,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        if command_id.is_empty() || name.is_empty() || !payload.is_object() {
            return Err(ClientError::input(BAD_COMMAND_MESSAGE));
        }
        let (reply, reply_rx) = oneshot::channel();
        let request = CommandRequest {
            expected_identity,
            command_id: command_id.to_string(),
            name: name.to_string(),
            payload,
            reply,
        };
        self.controls
            .send(ClientControl::Command(request))
            .map_err(|_| ClientError::runtime(COMMAND_STOPPED_MESSAGE))?;
        reply_rx
            .await
            .unwrap_or_else(|_| Err(ClientError::runtime(COMMAND_STOPPED_MESSAGE)))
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
    bound_identity: Option<String>,
    signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
    start_addr: u64,
) {
    let req = (&*request.command_id, &*request.name, &request.payload);
    let result = execute_command(req, bound_identity, signals, limit, start_addr).await;
    let _ = request.reply.send(result);
}

async fn execute_command(
    req: (&str, &str, &Value),
    mut bound_identity: Option<String>,
    mut signals: watch::Receiver<ConnectionSignal>,
    limit: Duration,
    mut start_addr: u64,
) -> Result<Value, ClientError> {
    let is_send = req.1 == SEND_MESSAGE;
    let mut retries_left = if is_send { SEND_MESSAGE_RETRY_LIMIT } else { 0 };
    loop {
        let (target, generation, try_addr) =
            wait_ready(&mut signals, bound_identity.as_deref(), start_addr).await?;
        let identity = bound_identity.get_or_insert_with(|| target.identity.clone());
        start_addr = try_addr;
        let outcome = run_try(req, &target, limit, &mut signals, generation, try_addr).await;
        if is_send
            && retries_left > 0
            && matches!(outcome, TryResult::AddressChanged | TryResult::Dropped(_))
        {
            retries_left = retries_left.saturating_sub(1);
            continue;
        }
        return finish_outcome(outcome, is_send, &mut signals, Some(identity), try_addr).await;
    }
}

async fn finish_outcome(
    outcome: TryResult,
    is_send: bool,
    signals: &mut watch::Receiver<ConnectionSignal>,
    bound: Option<&str>,
    try_addr: u64,
) -> Result<Value, ClientError> {
    if matches!(outcome, TryResult::TimedOut) {
        return Err(ClientError::transport(
            FailureReason::TimeLimit,
            SEND_NOT_CONFIRMED_MESSAGE,
        ));
    }
    confirm_after_change(signals, bound, try_addr).await?;
    match outcome {
        TryResult::Replied(value) => Ok(value),
        TryResult::Failed(error) => Err(error),
        TryResult::AddressChanged => Err(dropped_command_error(is_send, None)),
        TryResult::Dropped(error) => Err(dropped_command_error(is_send, error)),
        TryResult::TimedOut => Err(ClientError::transport(
            FailureReason::TimeLimit,
            SEND_NOT_CONFIRMED_MESSAGE,
        )),
    }
}

pub(crate) async fn confirm_after_change(
    signals: &mut watch::Receiver<ConnectionSignal>,
    bound_identity: Option<&str>,
    try_addr: u64,
) -> Result<(), ClientError> {
    if signals.borrow().address_generation != try_addr {
        wait_ready(signals, bound_identity, try_addr).await?;
    }
    Ok(())
}

fn dropped_command_error(is_send: bool, error: Option<ClientError>) -> ClientError {
    let fallback =
        || ClientError::transport(FailureReason::ConnectionBreak, COMMAND_DROPPED_MESSAGE);
    if is_send {
        fallback()
    } else {
        error.unwrap_or_else(fallback)
    }
}

async fn run_try(
    req: (&str, &str, &Value),
    target: &SessionTarget,
    limit: Duration,
    signals: &mut watch::Receiver<ConnectionSignal>,
    generation: u64,
    try_addr: u64,
) -> TryResult {
    let request = target
        .http
        .send_command(&target.session, req.0, req.1, req.2.clone());
    tokio::pin!(request);
    let dropped = wait_for_drop(signals, generation, try_addr);
    tokio::pin!(dropped);
    let race = async {
        tokio::select! {
            biased;
            outcome = &mut dropped => outcome,
            result = &mut request => http_outcome(result),
        }
    };
    if req.1 == SEND_MESSAGE {
        tokio::time::timeout(limit, race)
            .await
            .unwrap_or(TryResult::TimedOut)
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
    try_addr: u64,
) -> TryResult {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if state.address_generation != try_addr {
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
    bound_identity: Option<&str>,
    start_addr: u64,
) -> Result<(SessionTarget, u64, u64), ClientError> {
    loop {
        let state = { signals.borrow_and_update().clone() };
        if state.ready
            && let Some(target) = state.target
        {
            if bound_identity.is_some_and(|expected| expected != target.identity) {
                return Err(ClientError::protocol_with(
                    FailureReason::EnvironmentMismatch,
                    IDENTITY_MISMATCH_MESSAGE,
                ));
            }
            return Ok((target, state.generation, state.address_generation));
        }
        if let Some(failure) = state.failure {
            return Err(failure);
        }
        if (state.address_generation != start_addr || state.address_unconfirmed)
            && state.attempt_failure.is_some()
        {
            return Err(ClientError::runtime(ADDRESS_CHANGED_MESSAGE));
        }
        if signals.changed().await.is_err() {
            return Err(ClientError::runtime(COMMAND_STOPPED_MESSAGE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_wire::{Envelope, EnvelopeKind, decode_http, encode_http};
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Instant;

    const ENV_A: &str = "env-a";
    const ENV_B: &str = "env-b";
    const SETTINGS: &str = "server-settings-save";

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn sig(
        ep: u64,
        addr: u64,
        target: Option<(&HttpClient, &str, &str)>,
        attempt_failure: Option<ClientError>,
    ) -> ConnectionSignal {
        let target = target.map(|(http, tok, id)| SessionTarget {
            http: http.clone(),
            session: SessionToken::new(tok),
            identity: id.into(),
        });
        let ready = target.is_some();
        ConnectionSignal {
            ready,
            generation: ep,
            address_generation: addr,
            address_unconfirmed: addr > 0 && !ready,
            target,
            attempt_failure,
            failure: None,
        }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
    }

    async fn exec(
        id: &str,
        name: &str,
        rx: watch::Receiver<ConnectionSignal>,
        lim: Duration,
    ) -> Result<Value, ClientError> {
        let body = if name == SEND_MESSAGE {
            json!({"text": "hi"})
        } else {
            json!({"display_name": "Desk"})
        };
        execute_command((id, name, &body), Some(ENV_A.into()), rx, lim, 0).await
    }

    fn read_req(stream: &mut TcpStream) -> (Option<String>, Envelope) {
        let mut r = BufReader::new(stream);
        let (mut line, mut auth, mut len) = (String::new(), None, 0usize);
        while {
            line.clear();
            r.read_line(&mut line).expect("head") > 2
        } {
            if let Some((k, v)) = line.trim_end().split_once(':') {
                if k.eq_ignore_ascii_case("authorization") {
                    auth = Some(v.trim().into());
                } else if k.eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0u8; len];
        r.read_exact(&mut body).expect("body");
        (auth, decode_http(&body).expect("env"))
    }

    fn reply(s: &mut TcpStream, req: &Envelope, payload: Value) {
        let env = Envelope::new(
            EnvelopeKind::Reply,
            req.id.clone(),
            req.name.clone(),
            payload,
        );
        let body = encode_http(&env.unwrap()).expect("enc");
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(&body).unwrap();
        s.flush().unwrap();
    }

    fn bind_http() -> (TcpListener, HttpClient) {
        let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let h = HttpClient::new(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        (l, h)
    }

    fn auth_srv(
        reply_with: Option<(Value, Duration)>,
    ) -> (HttpClient, mpsc::Receiver<Option<String>>, Arc<AtomicUsize>) {
        let (l, h) = bind_http();
        let (tx, rx) = mpsc::channel();
        let cnt = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&cnt);
        thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut s, _)) = l.accept() else { return };
                c.fetch_add(1, Ordering::SeqCst);
                let (auth, req) = read_req(&mut s);
                let _ = tx.send(auth);
                if let Some((p, delay)) = &reply_with {
                    thread::sleep(*delay);
                    reply(&mut s, &req, p.clone());
                    return;
                }
            }
        });
        (h, rx, cnt)
    }

    fn on_seen(
        cmd: impl std::future::Future<Output = Result<Value, ClientError>>,
        seen: mpsc::Receiver<Option<String>>,
        tx: watch::Sender<ConnectionSignal>,
        next: ConnectionSignal,
    ) -> Result<Value, ClientError> {
        let sw = async {
            let _ = tokio::task::spawn_blocking(move || seen.recv_timeout(ms(1000))).await;
            tx.send_replace(next);
        };
        rt().block_on(async { tokio::join!(cmd, sw).0 })
    }

    fn run_try_err(
        id: &str,
        name: &str,
        rx: watch::Receiver<ConnectionSignal>,
        lim: Duration,
    ) -> ClientError {
        rt().block_on(exec(id, name, rx, lim)).unwrap_err()
    }

    #[test]
    fn b144_e46_send_message_try_reaches_its_limit_and_reports_unconfirmed() {
        let (http, seen, _) = auth_srv(Some((json!({}), ms(200))));
        let (_tx, rx) = watch::channel(sig(1, 0, Some((&http, "secret", ENV_A)), None));
        let t0 = Instant::now();
        let err = run_try_err("t", SEND_MESSAGE, rx, ms(60));
        assert!(t0.elapsed() < ms(180) && !err.is_blocking());
        assert_eq!(err.message(), SEND_NOT_CONFIRMED_MESSAGE);
        seen.recv_timeout(ms(1000)).unwrap();
    }

    #[test]
    fn b144_send_message_stops_after_two_retries_and_other_command_stops_after_one() {
        let (l, http) = bind_http();
        let cnt = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&cnt);
        thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut s, _)) = l.accept() else { return };
                c.fetch_add(1, Ordering::SeqCst);
                let _ = read_req(&mut s);
            }
        });
        let (_tx, rx) = watch::channel(sig(1, 0, Some((&http, "secret", ENV_A)), None));
        assert!(
            run_try_err("r", SEND_MESSAGE, rx, ms(5000))
                .message()
                .contains("dropped")
        );
        thread::sleep(ms(50));
        assert_eq!(cnt.load(Ordering::SeqCst), SEND_MESSAGE_RETRY_LIMIT + 1);
    }

    #[test]
    fn b144_a_new_try_after_a_break_starts_a_new_time_limit() {
        let (l, http) = bind_http();
        thread::spawn(move || {
            for i in 0..2 {
                let (mut s, _) = l.accept().unwrap();
                thread::spawn(move || {
                    let req = read_req(&mut s).1;
                    thread::sleep(ms(if i == 0 { 2000 } else { 500 }));
                    if i != 0 {
                        reply(&mut s, &req, json!({"cursor": 5}));
                    }
                });
            }
        });
        let (tx, rx) = watch::channel(sig(1, 0, Some((&http, "secret", ENV_A)), None));
        let sw = async {
            tokio::time::sleep(ms(500)).await;
            tx.send_replace(sig(2, 0, None, None));
            tokio::time::sleep(ms(100)).await;
            tx.send_replace(sig(3, 0, Some((&http, "secret", ENV_A)), None));
        };
        let cmd = exec("l", SEND_MESSAGE, rx, ms(1000));
        assert_eq!(
            rt().block_on(async { tokio::join!(cmd, sw).0 }).unwrap(),
            json!({"cursor": 5})
        );
    }

    #[test]
    fn b145_a43_other_command_has_no_time_limit_of_its_own() {
        let (http, _, _) = auth_srv(Some((json!({"cursor": 7}), ms(120))));
        let (_tx, rx) = watch::channel(sig(1, 0, Some((&http, "secret", ENV_A)), None));
        let t0 = Instant::now();
        assert_eq!(
            rt().block_on(exec("o", SETTINGS, rx, ms(30))).unwrap(),
            json!({"cursor": 7})
        );
        assert!(t0.elapsed() >= ms(100));
    }

    #[test]
    fn switching_signal_target_pairs_token_b_only_with_http_b() {
        let (ha, seen_a, cnt_a) = auth_srv(None);
        let (hb, auth_b, _) = auth_srv(Some((json!({"cursor": 9}), Duration::ZERO)));
        let sig_b = sig(3, 1, Some((&hb, "token-b", ENV_A)), None);
        let dbg = format!("{:?}", sig_b.target);
        assert!(dbg.contains("<redacted>") && !dbg.contains("token-b"));
        let (tx, rx) = watch::channel(sig(1, 0, Some((&ha, "token-a", ENV_A)), None));
        let cmd = exec("s", SEND_MESSAGE, rx, ms(5000));
        assert_eq!(
            on_seen(cmd, seen_a, tx, sig_b).unwrap(),
            json!({"cursor": 9})
        );
        assert_eq!(
            auth_b.recv_timeout(ms(1000)).unwrap(),
            Some("Bearer token-b".into())
        );
        assert_eq!(cnt_a.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn late_reply_after_address_change_to_other_identity_is_discarded() {
        let (ha, seen_a, _) = auth_srv(Some((json!({"cursor": 11}), ms(40))));
        let (hb, _, _) = auth_srv(None);
        let (tx, mut rx) = watch::channel(sig(1, 0, Some((&ha, "token-a", ENV_A)), None));
        let next = sig(2, 1, Some((&hb, "token-b", ENV_B)), None);
        let err = on_seen(
            exec("late", SETTINGS, rx.clone(), ms(5000)),
            seen_a,
            tx,
            next,
        )
        .unwrap_err();
        assert_eq!(err.reason(), Some(FailureReason::EnvironmentMismatch));
        let late = rt()
            .block_on(confirm_after_change(&mut rx, Some(ENV_A), 0))
            .unwrap_err();
        assert_eq!(late.reason(), Some(FailureReason::EnvironmentMismatch));
    }

    #[test]
    fn waiting_command_ends_when_new_address_never_answers() {
        let (tx, rx) = watch::channel(sig(1, 0, None, None));
        let fail = ClientError::transport(FailureReason::ConnectionBreak, "refused");
        let cmd = exec("u", SETTINGS, rx, ms(5000));
        let res = rt().block_on(async {
            tokio::pin!(cmd);
            tx.send_replace(sig(2, 1, None, None));
            assert!(tokio::time::timeout(ms(40), &mut cmd).await.is_err());
            tx.send_replace(sig(3, 1, None, Some(fail)));
            cmd.await
        });
        assert_eq!(res.unwrap_err().kind(), &ClientErrorKind::Runtime);
    }
}
