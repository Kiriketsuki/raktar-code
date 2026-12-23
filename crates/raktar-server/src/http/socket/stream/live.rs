//! Live event fan out, lag fill and subscription error frames.

use raktar_messages::{Event, from_text};
use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{Envelope, ErrorPayload, ErrorTag};

use super::super::super::respond::{REASON_WINDOW_FULL, reason_payload};
use super::super::window::{SUBSCRIPTION_WINDOW_MAX_ITEMS, WindowPush};
use super::catalog::{ReplayError, latest_sequence, live_update_envelope, stored_update_envelope};
use super::environment::{self, parts_for_event, read_part_value, update_envelope};
use super::thread::thread_update_envelope;
use super::{
    CatalogSubscription, ERROR_EVENT_DECODE, ERROR_OUTPUT_WINDOW_FULL, ERROR_STORE_READ,
    ERROR_UPDATE_ENCODE, StreamState, SubscriptionKind, queue_error,
};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

const ERROR_EVENT_SEQUENCE: &str = "committed event sequence is out of range";
const ERROR_ENVIRONMENT_READ: &str = "the environment part could not be read";
const ERROR_EVENT_DECODE: &str = "stored thread event could not be decoded";
const LAG_READ_LIMIT_EXTRA: usize = 1;
/// The B7 item limit plus one shows a lag gap that cannot fit the window.
const LAG_READ_LIMIT: usize = SUBSCRIPTION_WINDOW_MAX_ITEMS + LAG_READ_LIMIT_EXTRA;

enum LiveStep {
    Sent(CatalogSubscription),
    Failed {
        id: String,
        name: &'static str,
        payload: ErrorPayload,
    },
}

enum FillOutcome {
    Kept(CatalogSubscription),
    Failed {
        id: String,
        name: &'static str,
        payload: ErrorPayload,
    },
}

pub(super) fn dispatch_live_event(mut state: StreamState, live: LiveEvent) -> (StreamState, bool) {
    let Ok(sequence) = u64::try_from(live.sequence) else {
        log_sequence_invalid();
        return (state, false);
    };
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        match forward_subscription_live(subscription, sequence, &live) {
            LiveStep::Sent(next) => kept.push(next),
            LiveStep::Failed { id, name, payload } => {
                if !queue_error(&mut state, Some(id), name, payload) {
                    state.subscriptions = kept;
                    return (state, false);
                }
            }
        }
    }
    state.subscriptions = kept;
    (state, true)
}

fn forward_subscription_live(
    subscription: CatalogSubscription,
    sequence: u64,
    live: &LiveEvent,
) -> LiveStep {
    match subscription.kind {
        SubscriptionKind::Catalog => {
            if sequence <= subscription.cursor {
                return LiveStep::Sent(subscription);
            }
            forward_live_update(subscription, sequence, live)
        }
        SubscriptionKind::Thread => {
            if subscription.event_stream.as_deref() != Some(live.event.stream.as_str())
                || sequence <= subscription.cursor
            {
                return LiveStep::Sent(subscription);
            }
            forward_thread_live_update(subscription, sequence, &live.event)
        }
        SubscriptionKind::Environment => LiveStep::Sent(subscription),
    }
}

pub(super) async fn dispatch_environment_event(
    commands: &CommandHandle,
    mut state: StreamState,
    live: LiveEvent,
    identity: &str,
) -> (StreamState, bool) {
    let parts = parts_for_event(&live.event.event_type);
    if parts.is_empty() {
        return (state, true);
    }
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        if subscription.kind != SubscriptionKind::Environment {
            kept.push(subscription);
            continue;
        }
        match forward_environment_parts(commands, subscription, parts, identity).await {
            LiveStep::Sent(next) => kept.push(next),
            LiveStep::Failed { id, name, payload } => {
                if !queue_error(&mut state, Some(id), name, payload) {
                    state.subscriptions = kept;
                    return (state, false);
                }
            }
        }
    }
    state.subscriptions = kept;
    (state, true)
}

async fn forward_environment_parts(
    commands: &CommandHandle,
    mut subscription: CatalogSubscription,
    parts: &'static [raktar_wire::EnvironmentPart],
    identity: &str,
) -> LiveStep {
    for part in parts {
        let value = match read_part_value(commands, identity, *part).await {
            Ok(value) => value,
            Err(error) => {
                log_part_error(&error);
                return fail_subscription(subscription, internal_error(ERROR_ENVIRONMENT_READ));
            }
        };
        let Some(frame) = update_envelope(&subscription.id, *part, value) else {
            return fail_subscription(subscription, internal_error(ERROR_UPDATE_ENCODE));
        };
        if matches!(subscription.window.push(frame), WindowPush::Overflow) {
            return fail_subscription(subscription, window_full_error());
        }
    }
    LiveStep::Sent(subscription)
}

fn forward_live_update(
    subscription: CatalogSubscription,
    sequence: u64,
    live: &LiveEvent,
) -> LiveStep {
    let frame = live_update_envelope(&subscription.id, sequence, &live.event);
    push_catalog_frame(subscription, sequence, frame)
}

fn forward_stored_event(
    subscription: CatalogSubscription,
    sequence: u64,
    stored: &StoredEvent,
) -> LiveStep {
    let frame = stored_update_envelope(&subscription.id, stored, sequence);
    push_catalog_frame(subscription, sequence, frame)
}

fn push_catalog_frame(
    mut subscription: CatalogSubscription,
    sequence: u64,
    frame: Result<Envelope, ReplayError>,
) -> LiveStep {
    let frame = match frame {
        Ok(frame) => frame,
        Err(ReplayError::Parse) => {
            return fail_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
        }
        Err(ReplayError::SnapshotFallback | ReplayError::Internal) => {
            return fail_subscription(subscription, internal_error(ERROR_UPDATE_ENCODE));
        }
    };
    match subscription.window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => {
            subscription.cursor = sequence;
            LiveStep::Sent(subscription)
        }
        WindowPush::Overflow => fail_subscription(subscription, window_full_error()),
    }
}

fn forward_thread_live_update(
    mut subscription: CatalogSubscription,
    sequence: u64,
    event: &Event,
) -> LiveStep {
    let Ok(frame) = thread_update_envelope(&subscription.id, sequence, event) else {
        return fail_subscription(subscription, internal_error(ERROR_UPDATE_ENCODE));
    };
    match subscription.window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => {
            subscription.cursor = sequence;
            LiveStep::Sent(subscription)
        }
        WindowPush::Overflow => fail_subscription(subscription, window_full_error()),
    }
}

fn fail_subscription(mut subscription: CatalogSubscription, payload: ErrorPayload) -> LiveStep {
    let name = subscription.stream_name();
    subscription.first.clear();
    subscription.window.clear();
    LiveStep::Failed {
        id: subscription.id,
        name,
        payload,
    }
}

fn log_part_error(error: &crate::environment_parts::EnvironmentPartsError) {
    tracing::error!(
        component = COMPONENT,
        event = "environment_part_read_failed",
        error_tag = error.tag(),
        message = error.message()
    );
}

fn window_full_error() -> ErrorPayload {
    reason_payload(
        ErrorTag::InternalError,
        ERROR_OUTPUT_WINDOW_FULL,
        REASON_WINDOW_FULL,
    )
}

pub(super) async fn fill_lag(
    commands: &CommandHandle,
    mut state: StreamState,
    identity: &str,
) -> (StreamState, bool) {
    if state.subscriptions.is_empty() {
        return (state, true);
    }
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => {
            log_lag_read_failed();
            return fail_all_subscriptions(state);
        }
    };
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        let outcome = match subscription.kind {
            SubscriptionKind::Environment => {
                refresh_environment(commands, subscription, identity).await
            }
            SubscriptionKind::Catalog => fill_subscription(commands, subscription, latest).await,
            SubscriptionKind::Thread => {
                fill_thread_subscription(commands, subscription, latest).await
            }
        };
        match outcome {
            FillOutcome::Kept(next) => kept.push(next),
            FillOutcome::Failed { id, name, payload } => {
                if !queue_error(&mut state, Some(id), name, payload) {
                    state.subscriptions = kept;
                    return (state, false);
                }
            }
        }
    }
    state.subscriptions = kept;
    (state, true)
}

fn fail_all_subscriptions(mut state: StreamState) -> (StreamState, bool) {
    let subscriptions = std::mem::take(&mut state.subscriptions);
    for subscription in subscriptions {
        let name = subscription.stream_name();
        let payload = window_full_error();
        if !queue_error(&mut state, Some(subscription.id), name, payload) {
            return (state, false);
        }
    }
    (state, true)
}

async fn refresh_environment(
    commands: &CommandHandle,
    mut subscription: CatalogSubscription,
    identity: &str,
) -> FillOutcome {
    let snapshot = match environment::read_environment_snapshot(commands, identity).await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            log_part_error(&error);
            return environment_failed(subscription, internal_error(ERROR_ENVIRONMENT_READ));
        }
    };
    let Some(frame) = environment::snapshot_envelope(&subscription.id, &snapshot) else {
        return environment_failed(subscription, internal_error(ERROR_UPDATE_ENCODE));
    };
    match subscription.window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => FillOutcome::Kept(subscription),
        WindowPush::Overflow => environment_failed(subscription, window_full_error()),
    }
}

fn environment_failed(mut subscription: CatalogSubscription, payload: ErrorPayload) -> FillOutcome {
    let name = subscription.stream_name();
    subscription.first.clear();
    subscription.window.clear();
    FillOutcome::Failed {
        id: subscription.id,
        name,
        payload,
    }
}

async fn fill_subscription(
    commands: &CommandHandle,
    subscription: CatalogSubscription,
    latest: u64,
) -> FillOutcome {
    if subscription.cursor >= latest {
        return FillOutcome::Kept(subscription);
    }
    let filter = match lag_read_filter(subscription.cursor, latest) {
        Ok(filter) => filter,
        Err(()) => {
            log_lag_read_failed();
            return failed_subscription(subscription, window_full_error());
        }
    };
    let events = match commands.read_events(filter).await {
        Ok(events) => events,
        Err(_) => {
            log_lag_read_failed();
            return failed_subscription(subscription, window_full_error());
        }
    };
    if events.len() > SUBSCRIPTION_WINDOW_MAX_ITEMS {
        return failed_subscription(subscription, window_full_error());
    }
    fill_from_events(subscription, &events)
}

fn failed_subscription(
    mut subscription: CatalogSubscription,
    payload: ErrorPayload,
) -> FillOutcome {
    let name = subscription.stream_name();
    subscription.first.clear();
    subscription.window.clear();
    FillOutcome::Failed {
        id: subscription.id,
        name,
        payload,
    }
}

fn lag_read_filter(cursor: u64, latest: u64) -> Result<EventFilter, ()> {
    let start = i64::try_from(cursor).map_err(|_| ())?;
    let end = i64::try_from(latest).map_err(|_| ())?;
    let limit = u32::try_from(LAG_READ_LIMIT).map_err(|_| ())?;
    Ok(EventFilter {
        start,
        end: Some(end),
        stream: None,
        event_type: None,
        command_id: None,
        limit: Some(limit),
    })
}

fn fill_from_events(mut subscription: CatalogSubscription, events: &[StoredEvent]) -> FillOutcome {
    for stored in events {
        let Ok(sequence) = u64::try_from(stored.seq) else {
            log_sequence_invalid();
            return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
        };
        if sequence <= subscription.cursor {
            continue;
        }
        match forward_stored_event(subscription, sequence, stored) {
            LiveStep::Sent(next) => subscription = next,
            LiveStep::Failed { id, name, payload } => {
                return FillOutcome::Failed { id, name, payload };
            }
        }
    }
    FillOutcome::Kept(subscription)
}

async fn fill_thread_subscription(
    commands: &CommandHandle,
    subscription: CatalogSubscription,
    latest: u64,
) -> FillOutcome {
    if subscription.cursor >= latest {
        return FillOutcome::Kept(subscription);
    }
    let Some(event_stream) = subscription.event_stream.clone() else {
        return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
    };
    let filter = match lag_thread_read_filter(subscription.cursor, latest, &event_stream) {
        Ok(filter) => filter,
        Err(()) => {
            log_lag_read_failed();
            return failed_subscription(subscription, window_full_error());
        }
    };
    let events = match commands.read_events(filter).await {
        Ok(events) => events,
        Err(_) => {
            log_lag_read_failed();
            return failed_subscription(subscription, window_full_error());
        }
    };
    if events.len() > SUBSCRIPTION_WINDOW_MAX_ITEMS {
        return failed_subscription(subscription, window_full_error());
    }
    fill_thread_from_events(subscription, &events)
}

fn lag_thread_read_filter(cursor: u64, latest: u64, event_stream: &str) -> Result<EventFilter, ()> {
    let start = i64::try_from(cursor).map_err(|_| ())?;
    let end = i64::try_from(latest).map_err(|_| ())?;
    let limit = u32::try_from(LAG_READ_LIMIT).map_err(|_| ())?;
    Ok(EventFilter {
        start,
        end: Some(end),
        stream: Some(event_stream.to_string()),
        event_type: None,
        command_id: None,
        limit: Some(limit),
    })
}

fn fill_thread_from_events(
    mut subscription: CatalogSubscription,
    events: &[StoredEvent],
) -> FillOutcome {
    for stored in events {
        let Ok(sequence) = u64::try_from(stored.seq) else {
            log_sequence_invalid();
            return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
        };
        if sequence <= subscription.cursor {
            continue;
        }
        let Ok(event) = from_text::<Event>(&stored.payload) else {
            log_sequence_invalid();
            return failed_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
        };
        match forward_thread_live_update(subscription, sequence, &event) {
            LiveStep::Sent(next) => subscription = next,
            LiveStep::Failed { id, name, payload } => {
                return FillOutcome::Failed { id, name, payload };
            }
        }
    }
    FillOutcome::Kept(subscription)
}

pub(super) fn internal_error(message: &'static str) -> ErrorPayload {
    ErrorPayload::new(ErrorTag::InternalError, message)
}

fn log_lag_read_failed() {
    tracing::error!(
        component = COMPONENT,
        event = "stream_lag_read_failed",
        error_tag = "internal-error",
        message = ERROR_STORE_READ
    );
}

fn log_sequence_invalid() {
    tracing::error!(
        component = COMPONENT,
        event = "live_event_sequence_invalid",
        error_tag = "internal-error",
        message = ERROR_EVENT_SEQUENCE
    );
}

pub(super) fn log_lagged(skipped: u64) {
    tracing::debug!(
        component = COMPONENT,
        event = "stream_lagged",
        skipped = skipped,
        message = "subscription stream lagged behind committed events"
    );
}

#[cfg(test)]
mod tests {
    use super::lag_read_filter;

    #[test]
    fn b188_lag_read_limit_is_the_window_item_limit_plus_one() {
        let filter = lag_read_filter(3, 2_000).expect("filter");
        assert_eq!(filter.start, 3);
        assert_eq!(filter.end, Some(2_000));
        assert_eq!(filter.limit, Some(1_001));
    }
}
