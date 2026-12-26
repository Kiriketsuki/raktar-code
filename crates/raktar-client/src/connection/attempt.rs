//! One connection attempt: card read, session start, socket and snapshot.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use raktar_wire::{
    ENVIRONMENT_STREAM, Envelope, EnvelopeKind, ErrorTag, SessionToken, StartupToken,
    SubscribeRequest,
};
use serde_json::{Map, Value};

use crate::catalog_view::ProfileStamp;
use crate::commands::SessionTarget;
use crate::error::{ClientError, ClientErrorKind};
use crate::failure::FailureReason;
use crate::http::HttpClient;
use crate::socket::Socket;

const TIME_LIMIT_MESSAGE: &str = "the attempt reached its time limit";
const NO_CREDENTIAL_MESSAGE: &str = "no credential";
const ENVIRONMENT_MISMATCH_MESSAGE: &str = "environment mismatch";
const CARD_IDENTITY_MESSAGE: &str = "the environment card identity is not valid";
const ENVIRONMENT_CONNECTION_ID: &str = "environment";
/// Time limit of one local connection attempt. Spec 14 B74.
pub const ATTEMPT_TIME_LIMIT: Duration = Duration::from_secs(15);
/// Wait for the first live environment snapshot after the socket opens. Spec 14 B146.
pub const FIRST_LIVE_TIME_LIMIT: Duration = Duration::from_secs(75);
/// Wait between session start retries while the server answers unavailable.
pub const SESSION_START_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Intervals of one local connection attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptTiming {
    pub setup_limit: Duration,
    pub first_live_limit: Duration,
    pub session_start_retry_delay: Duration,
}

impl Default for AttemptTiming {
    fn default() -> Self {
        Self {
            setup_limit: ATTEMPT_TIME_LIMIT,
            first_live_limit: FIRST_LIVE_TIME_LIMIT,
            session_start_retry_delay: SESSION_START_RETRY_DELAY,
        }
    }
}

/// Supplies a fresh startup token for each session start.
pub type StartupTokenSource =
    Box<dyn Fn() -> Result<StartupToken, ClientError> + Send + Sync + 'static>;
pub(super) type SharedTokenSource =
    Arc<dyn Fn() -> Result<StartupToken, ClientError> + Send + Sync>;
pub(super) type KeptIdentity = Arc<Mutex<Option<String>>>;

pub(super) type AttemptResult = Result<ReadyConnection, ClientError>;

pub(super) struct ReadyConnection {
    pub(super) socket: Socket,
    pub(super) target: SessionTarget,
    pub(super) profile_stamp: Option<ProfileStamp>,
}

pub(super) fn spawn_attempt(
    http: &HttpClient,
    base_url: &str,
    startup_token_source: SharedTokenSource,
    session: Option<SessionTarget>,
    kept_identity: KeptIdentity,
    timing: AttemptTiming,
) -> tokio::task::JoinHandle<AttemptResult> {
    tokio::spawn(attempt_connection(
        http.clone(),
        base_url.to_string(),
        startup_token_source,
        session,
        kept_identity,
        timing,
    ))
}

async fn attempt_connection(
    http: HttpClient,
    base_url: String,
    startup_token_source: SharedTokenSource,
    session: Option<SessionTarget>,
    kept_identity: KeptIdentity,
    timing: AttemptTiming,
) -> AttemptResult {
    let limit = AttemptLimit::start(timing.setup_limit);
    let setup = setup_connection(
        http,
        base_url,
        startup_token_source,
        session,
        kept_identity,
        timing.session_start_retry_delay,
    );
    let (mut socket, target, identity) = match limit.run(setup).await {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => return Err(error),
        Err(_) => {
            return Err(ClientError::transport(
                FailureReason::TimeLimit,
                TIME_LIMIT_MESSAGE,
            ));
        }
    };
    let live_limit = AttemptLimit::start(timing.first_live_limit);
    let snapshot = first_environment_snapshot(&mut socket, &identity);
    match live_limit.run(snapshot).await {
        Ok(Ok(profile_stamp)) => Ok(ReadyConnection {
            socket,
            target,
            profile_stamp,
        }),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(ClientError::transport(
            FailureReason::TimeLimit,
            TIME_LIMIT_MESSAGE,
        )),
    }
}

/// One time limit phase of a connection attempt.
struct AttemptLimit {
    deadline: tokio::time::Instant,
}

impl AttemptLimit {
    fn start(limit: Duration) -> Self {
        let now = tokio::time::Instant::now();
        let deadline = now.checked_add(limit).unwrap_or(now);
        Self { deadline }
    }

    async fn run<F: Future>(&self, future: F) -> Result<F::Output, tokio::time::error::Elapsed> {
        tokio::time::timeout_at(self.deadline, future).await
    }
}

async fn setup_connection(
    http: HttpClient,
    base_url: String,
    startup_token_source: SharedTokenSource,
    session: Option<SessionTarget>,
    kept_identity: KeptIdentity,
    retry_delay: Duration,
) -> Result<(Socket, SessionTarget, String), ClientError> {
    let identity = read_card_identity(&http, &kept_identity).await?;
    let reusable = session.filter(|target| target.http.base_url() == http.base_url());
    let session = match reusable {
        Some(target) => target.session,
        None => start_session_with_retry(&http, &startup_token_source, retry_delay).await?,
    };
    let pass = http.request_pass(&session).await?.pass;
    let socket = Socket::open(&base_url, &pass).await?;
    Ok((
        socket,
        SessionTarget {
            http,
            session,
            identity: identity.clone(),
        },
        identity,
    ))
}

async fn read_card_identity(
    http: &HttpClient,
    kept_identity: &KeptIdentity,
) -> Result<String, ClientError> {
    let card = http.environment_card().await?;
    let identity = card
        .get("environment_identity")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ClientError::protocol(CARD_IDENTITY_MESSAGE))?
        .to_string();
    let mut kept = kept_identity
        .lock()
        .map_err(|_| ClientError::runtime("the kept identity lock is poisoned"))?;
    let existing = kept.clone();
    match existing {
        Some(expected) if expected != identity => Err(ClientError::protocol_with(
            FailureReason::EnvironmentMismatch,
            ENVIRONMENT_MISMATCH_MESSAGE,
        )),
        Some(_) => Ok(identity),
        None => {
            *kept = Some(identity.clone());
            Ok(identity)
        }
    }
}

async fn first_environment_snapshot(
    socket: &mut Socket,
    expected_identity: &str,
) -> Result<Option<ProfileStamp>, ClientError> {
    let request = SubscribeRequest::default();
    socket
        .subscribe(ENVIRONMENT_CONNECTION_ID, ENVIRONMENT_STREAM, &request)
        .await?;
    let snapshot = socket
        .receive_environment_snapshot(ENVIRONMENT_CONNECTION_ID)
        .await?;
    if snapshot.environment_identity() != Some(expected_identity) {
        return Err(ClientError::protocol_with(
            FailureReason::EnvironmentMismatch,
            ENVIRONMENT_MISMATCH_MESSAGE,
        ));
    }
    let profile_stamp = ProfileStamp::from_environment_profile(&snapshot.environment_profile);
    let unsubscribe = Envelope::new(
        EnvelopeKind::Unsubscribe,
        Some(ENVIRONMENT_CONNECTION_ID.to_string()),
        ENVIRONMENT_STREAM,
        Value::Object(Map::new()),
    )?;
    socket.send(&unsubscribe).await?;
    Ok(profile_stamp)
}

async fn start_session_with_retry(
    http: &HttpClient,
    startup_token_source: &SharedTokenSource,
    retry_delay: Duration,
) -> Result<SessionToken, ClientError> {
    loop {
        let startup_token = startup_token_source().map_err(|_| {
            ClientError::input_with(FailureReason::NoCredential, NO_CREDENTIAL_MESSAGE)
        })?;
        match http.start_session(&startup_token).await {
            Ok(reply) => return Ok(reply.session_token),
            Err(error) if retries_session_start(&error) => {
                tokio::time::sleep(retry_delay).await;
            }
            Err(error) => return Err(error),
        }
    }
}

fn retries_session_start(error: &ClientError) -> bool {
    matches!(
        error.kind(),
        ClientErrorKind::Server(payload) if payload.tag == ErrorTag::Unavailable
    ) || matches!(error.kind(), ClientErrorKind::Transport)
}
