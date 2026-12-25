//! Pure polling and lookup helpers for the desktop shell connection.

use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::SystemTime;

use raktar_client::{
    CatalogStreamEvent, ClientError, StartupTokenSource, Subscription, ThreadStreamEvent,
};
use raktar_wire::{ErrorPayload, ErrorTag, StartupToken};

use crate::promoting_draft_recovery::PromotingAnswer;
use crate::startup_secret::{StartupSecret, current_window_number};

const TOKEN_CLOCK_MESSAGE: &str = "the startup token clock is not valid";
const TOKEN_DERIVE_MESSAGE: &str = "the startup token could not be derived";
const DETAILS_REASON_FIELD: &str = "reason";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";

pub(super) enum Polled<T> {
    Pending,
    Closed,
    Event(T),
}

pub(super) struct ThreadLookup {
    pub(super) environment_id: Option<String>,
    pub(super) subscription: Subscription<ThreadStreamEvent>,
}

pub(super) enum LookupOutcome {
    Keep,
    Answer(PromotingAnswer),
    Drop,
}

pub(super) fn poll_lookup(lookup: &mut ThreadLookup) -> LookupOutcome {
    loop {
        match poll_subscription(&mut lookup.subscription) {
            Polled::Pending => return LookupOutcome::Keep,
            Polled::Closed => {
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Snapshot(_)) => {
                return LookupOutcome::Answer(PromotingAnswer::HasMessageOrRun);
            }
            Polled::Event(ThreadStreamEvent::Error(payload)) => {
                if is_unknown_thread_payload(&payload) {
                    return LookupOutcome::Answer(PromotingAnswer::UnknownThread);
                }
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Failed(error)) => {
                if is_unknown_thread_client(&error) {
                    return LookupOutcome::Answer(PromotingAnswer::UnknownThread);
                }
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Update(_))
            | Polled::Event(ThreadStreamEvent::Marker) => {}
            Polled::Event(ThreadStreamEvent::Closed) => {
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
        }
    }
}

pub(super) fn is_unknown_thread_payload(payload: &ErrorPayload) -> bool {
    payload.tag == ErrorTag::NotFound
        && payload
            .details
            .as_ref()
            .and_then(|details| details.get(DETAILS_REASON_FIELD))
            .and_then(serde_json::Value::as_str)
            == Some(UNKNOWN_THREAD_REASON)
}

pub(super) fn is_unknown_thread_client(error: &ClientError) -> bool {
    match error.kind() {
        raktar_client::ClientErrorKind::Server(payload) => {
            is_unknown_thread_payload(payload.as_ref())
        }
        _ => false,
    }
}

pub(super) fn poll_subscription<T>(subscription: &mut Subscription<T>) -> Polled<T> {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(subscription.next());
    match future.as_mut().poll(&mut context) {
        Poll::Ready(Some(event)) => Polled::Event(event),
        Poll::Ready(None) => Polled::Closed,
        Poll::Pending => Polled::Pending,
    }
}

pub(super) fn is_terminal_catalog(event: &CatalogStreamEvent) -> bool {
    matches!(
        event,
        CatalogStreamEvent::Error(_) | CatalogStreamEvent::Closed | CatalogStreamEvent::Failed(_)
    )
}

pub(super) fn is_terminal_thread(event: &ThreadStreamEvent) -> bool {
    matches!(
        event,
        ThreadStreamEvent::Error(_) | ThreadStreamEvent::Closed | ThreadStreamEvent::Failed(_)
    )
}

pub(super) fn token_source(secret: StartupSecret) -> StartupTokenSource {
    Box::new(move || {
        let clock = SystemTime::now();
        let window =
            current_window_number(clock).map_err(|_| ClientError::input(TOKEN_CLOCK_MESSAGE))?;
        let token = secret
            .startup_token(window)
            .map_err(|_| ClientError::input(TOKEN_DERIVE_MESSAGE))?;
        Ok(StartupToken::new(token))
    })
}
