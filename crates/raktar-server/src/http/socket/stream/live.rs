//! Live event fan out, lag fill and subscription error frames.

use std::collections::HashSet;

use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{CatalogChange, Envelope, ErrorPayload, ErrorTag};

use super::super::super::respond::{REASON_WINDOW_FULL, reason_payload};
use super::super::window::{SUBSCRIPTION_WINDOW_MAX_ITEMS, WindowPush};
use super::catalog::latest_sequence;
use super::catalog::{
    CatalogEventKind, catalog_event_kind, catalog_update_envelope, cursor_only_update_envelope,
};
use super::catalog_row;
use super::catalog_row_resolve::{resolve_legacy_live_changes, resolve_live_changes};
use super::environment::{self, parts_for_event, read_part_value, update_envelope};
use super::replay::{ReplayError, live_envelope, stored_envelope};
use super::thread;
use super::{
    CatalogSubscription, ERROR_EVENT_DECODE, ERROR_OUTPUT_WINDOW_FULL, ERROR_STORE_READ,
    ERROR_UPDATE_ENCODE, StreamState, SubscriptionKind, queue_error,
};
use crate::command_task::{CatalogRowRef, CommandHandle, LiveEvent};
use crate::logging::COMPONENT;
use crate::thread_parts;

const ERROR_EVENT_SEQUENCE: &str = "committed event sequence is out of range";
const ERROR_ENVIRONMENT_READ: &str = "the environment part could not be read";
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

type ResolvedCatalogChanges = Result<Vec<CatalogChange>, ReplayError>;

#[cfg(test)]
pub(super) fn dispatch_live_event(state: StreamState, live: LiveEvent) -> (StreamState, bool) {
    dispatch_live_event_inner(state, &live, None, None, Ok(false))
}

pub(super) async fn dispatch_live_event_with_commands(
    commands: &CommandHandle,
    state: StreamState,
    live: LiveEvent,
) -> (StreamState, bool) {
    let (hint, resolved) = if has_pending_catalog_subscription(&state, &live) {
        resolve_catalog_live_event(commands, &live).await
    } else {
        (None, None)
    };
    let thread_item_hidden = resolve_thread_item_hidden(commands, &state, &live).await;
    dispatch_live_event_inner(
        state,
        &live,
        hint.as_deref(),
        resolved.as_ref(),
        thread_item_hidden,
    )
}

fn has_pending_catalog_subscription(state: &StreamState, live: &LiveEvent) -> bool {
    let Ok(sequence) = u64::try_from(live.sequence) else {
        return false;
    };
    state
        .subscriptions
        .iter()
        .any(|sub| sub.kind == SubscriptionKind::Catalog && sequence > sub.cursor)
}

async fn resolve_catalog_live_event(
    commands: &CommandHandle,
    live: &LiveEvent,
) -> (Option<Vec<CatalogRowRef>>, Option<ResolvedCatalogChanges>) {
    let hint = commands.catalog_row_hint(live.sequence);
    if let Some(refs) = hint {
        let resolved = if refs.is_empty() {
            None
        } else {
            Some(resolve_live_changes(commands, &refs).await)
        };
        return (Some(refs), resolved);
    }
    let Some(kind) = catalog_event_kind(&live.event.event_type) else {
        return (None, None);
    };
    match catalog_row::catalog_row_ref_for_event(&live.event) {
        Ok(Some(row_ref)) => {
            let refs = vec![row_ref];
            let result = if matches!(kind, CatalogEventKind::ThreadRowChanged) {
                resolve_live_changes(commands, &refs).await
            } else {
                resolve_legacy_live_changes(commands, &refs, &live.event).await
            };
            (Some(refs), Some(result))
        }
        Ok(None) | Err(_) => (Some(Vec::new()), None),
    }
}

async fn resolve_thread_item_hidden(
    commands: &CommandHandle,
    state: &StreamState,
    live: &LiveEvent,
) -> Result<bool, ()> {
    let has_thread_sub = state.subscriptions.iter().any(|sub| {
        sub.kind == SubscriptionKind::Thread
            && sub.event_stream.as_deref() == Some(live.event.stream.as_str())
    });
    if !has_thread_sub {
        return Ok(false);
    }
    let Some(run_id) = thread::hidden_item_run_id(&live.event) else {
        return Ok(false);
    };
    thread_parts::run_items_hidden_for_run(&commands.store_handle(), &run_id)
        .await
        .map_err(|_| log_lag_read_failed())
}

fn dispatch_live_event_inner(
    mut state: StreamState,
    live: &LiveEvent,
    hint: Option<&[CatalogRowRef]>,
    resolved: Option<&ResolvedCatalogChanges>,
    thread_item_hidden: Result<bool, ()>,
) -> (StreamState, bool) {
    let Ok(sequence) = u64::try_from(live.sequence) else {
        log_sequence_invalid();
        return (state, false);
    };
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        match forward_subscription_live(
            subscription,
            sequence,
            live,
            hint,
            resolved,
            thread_item_hidden,
        ) {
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
    mut subscription: CatalogSubscription,
    sequence: u64,
    live: &LiveEvent,
    hint: Option<&[CatalogRowRef]>,
    resolved: Option<&ResolvedCatalogChanges>,
    thread_item_hidden: Result<bool, ()>,
) -> LiveStep {
    match subscription.kind {
        SubscriptionKind::Catalog => {
            if sequence <= subscription.cursor {
                return LiveStep::Sent(subscription);
            }
            match hint {
                Some(refs) if !refs.is_empty() => {
                    forward_catalog_resolved(subscription, sequence, resolved)
                }
                _ => forward_catalog_cursor_only(subscription, sequence),
            }
        }
        SubscriptionKind::Thread => {
            if subscription.event_stream.as_deref() != Some(live.event.stream.as_str())
                || sequence <= subscription.cursor
            {
                return LiveStep::Sent(subscription);
            }
            match thread_item_hidden {
                Ok(true) => {
                    subscription.cursor = sequence;
                    LiveStep::Sent(subscription)
                }
                Ok(false) => forward_live_update(subscription, sequence, live),
                Err(()) => fail_subscription(subscription, internal_error(ERROR_STORE_READ)),
            }
        }
        SubscriptionKind::Environment => LiveStep::Sent(subscription),
    }
}

fn forward_catalog_cursor_only(subscription: CatalogSubscription, sequence: u64) -> LiveStep {
    let frame = cursor_only_update_envelope(&subscription.id, sequence);
    push_frame(subscription, sequence, frame)
}

fn forward_catalog_resolved(
    subscription: CatalogSubscription,
    sequence: u64,
    resolved: Option<&ResolvedCatalogChanges>,
) -> LiveStep {
    let Some(resolved) = resolved else {
        return forward_catalog_cursor_only(subscription, sequence);
    };
    let changes = match resolved {
        Ok(changes) => changes,
        Err(ReplayError::Parse) => {
            return fail_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
        }
        Err(_) => {
            return fail_subscription(subscription, internal_error(ERROR_UPDATE_ENCODE));
        }
    };
    if changes.is_empty() {
        return forward_catalog_cursor_only(subscription, sequence);
    }
    let mut current = subscription;
    for change in changes {
        let frame = catalog_update_envelope(&current.id, sequence, Some(change.clone()));
        match push_frame(current, sequence, frame) {
            LiveStep::Sent(next) => current = next,
            failed => return failed,
        }
    }
    LiveStep::Sent(current)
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
    let frame = live_envelope(
        subscription.kind,
        &subscription.id,
        sequence,
        &live.event,
        subscription.stream_text,
    );
    push_frame(subscription, sequence, frame)
}

fn forward_stored_event(
    subscription: CatalogSubscription,
    sequence: u64,
    stored: &StoredEvent,
) -> LiveStep {
    let frame = stored_envelope(
        subscription.kind,
        &subscription.id,
        stored,
        sequence,
        subscription.stream_text,
    );
    push_frame(subscription, sequence, frame)
}

fn push_frame(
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
            SubscriptionKind::Catalog | SubscriptionKind::Thread => {
                fill_subscription(commands, subscription, latest).await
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
    let stream = match subscription.kind {
        SubscriptionKind::Thread => match subscription.event_stream.clone() {
            Some(stream) => Some(stream),
            None => return failed_subscription(subscription, internal_error(ERROR_STORE_READ)),
        },
        SubscriptionKind::Catalog | SubscriptionKind::Environment => None,
    };
    let filter = match lag_read_filter(subscription.cursor, latest, stream.as_deref()) {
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
    match subscription.kind {
        SubscriptionKind::Catalog => {
            fill_catalog_from_events(commands, subscription, &events).await
        }
        SubscriptionKind::Thread => fill_thread_from_events(commands, subscription, &events).await,
        SubscriptionKind::Environment => fill_from_events(subscription, &events, &HashSet::new()),
    }
}

async fn fill_thread_from_events(
    commands: &CommandHandle,
    subscription: CatalogSubscription,
    events: &[StoredEvent],
) -> FillOutcome {
    let hidden_runs = match thread::collect_hidden_item_runs(commands, events).await {
        Ok(hidden_runs) => hidden_runs,
        Err(ReplayError::Parse) => {
            return failed_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
        }
        Err(_) => {
            return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
        }
    };
    fill_from_events(subscription, events, &hidden_runs)
}

async fn fill_catalog_from_events(
    commands: &CommandHandle,
    subscription: CatalogSubscription,
    events: &[StoredEvent],
) -> FillOutcome {
    let rows = match catalog_row::read_catalog_rows(commands).await {
        Ok(rows) => rows,
        Err(_) => {
            log_lag_read_failed();
            return failed_subscription(subscription, window_full_error());
        }
    };
    let frames = match catalog_row::build_catalog_frames(&subscription.id, events, &rows) {
        Ok(frames) => frames,
        Err(ReplayError::Parse) => {
            return failed_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
        }
        Err(_) => {
            return failed_subscription(subscription, internal_error(ERROR_UPDATE_ENCODE));
        }
    };
    let mut current = subscription;
    for (stored, frame) in events.iter().zip(frames) {
        let Ok(sequence) = u64::try_from(stored.seq) else {
            log_sequence_invalid();
            return failed_subscription(current, internal_error(ERROR_STORE_READ));
        };
        if sequence <= current.cursor {
            continue;
        }
        match push_frame(current, sequence, Ok(frame)) {
            LiveStep::Sent(next) => current = next,
            LiveStep::Failed { id, name, payload } => {
                return FillOutcome::Failed { id, name, payload };
            }
        }
    }
    FillOutcome::Kept(current)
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

fn lag_read_filter(cursor: u64, latest: u64, stream: Option<&str>) -> Result<EventFilter, ()> {
    let start = i64::try_from(cursor).map_err(|_| ())?;
    let end = i64::try_from(latest).map_err(|_| ())?;
    let limit = u32::try_from(LAG_READ_LIMIT).map_err(|_| ())?;
    Ok(EventFilter {
        start,
        end: Some(end),
        stream: stream.map(str::to_string),
        event_type: None,
        command_id: None,
        limit: Some(limit),
    })
}

fn fill_from_events(
    mut subscription: CatalogSubscription,
    events: &[StoredEvent],
    hidden_runs: &HashSet<String>,
) -> FillOutcome {
    for stored in events {
        let Ok(sequence) = u64::try_from(stored.seq) else {
            log_sequence_invalid();
            return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
        };
        if sequence <= subscription.cursor {
            continue;
        }
        if subscription.kind == SubscriptionKind::Thread {
            match thread::stored_event_is_hidden_item(stored, hidden_runs) {
                Ok(true) => {
                    subscription.cursor = sequence;
                    continue;
                }
                Ok(false) => {}
                Err(ReplayError::Parse) => {
                    return failed_subscription(subscription, internal_error(ERROR_EVENT_DECODE));
                }
                Err(_) => {
                    return failed_subscription(subscription, internal_error(ERROR_STORE_READ));
                }
            }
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
    use raktar_messages::{Event, Value};

    use super::{has_pending_catalog_subscription, lag_read_filter};
    use crate::command_task::LiveEvent;
    use crate::http::socket::stream::{CatalogSubscription, StreamState};

    fn live_at(sequence: i64) -> LiveEvent {
        LiveEvent {
            sequence,
            event: Event {
                event_sequence: u64::try_from(sequence).unwrap_or(0),
                event_id: format!("event-{sequence}"),
                command_id: None,
                stream: "thread:thread-1".to_string(),
                stream_position: 1,
                event_type: "thread.renamed".to_string(),
                occurred_at: "2027-01-01T00:00:00Z".to_string(),
                run_id: None,
                turn_step_id: None,
                payload: Value::Record(Vec::new()),
            },
        }
    }

    #[test]
    fn b188_lag_read_limit_is_the_window_item_limit_plus_one() {
        let filter = lag_read_filter(3, 2_000, None).expect("filter");
        assert_eq!(filter.start, 3);
        assert_eq!(filter.end, Some(2_000));
        assert_eq!(filter.limit, Some(1_001));
    }

    #[test]
    fn task_515_catalog_row_read_runs_only_for_pending_catalog_subscription() {
        let mut state = StreamState::new();
        assert!(!has_pending_catalog_subscription(&state, &live_at(5)));

        state.subscriptions.push(CatalogSubscription::new_thread(
            "thread-sub".to_string(),
            0,
            "thread:thread-1".to_string(),
        ));
        state
            .subscriptions
            .push(CatalogSubscription::new_environment("env-sub".to_string()));
        assert!(!has_pending_catalog_subscription(&state, &live_at(5)));

        state
            .subscriptions
            .push(CatalogSubscription::new("cat-sub".to_string(), 5));
        assert!(!has_pending_catalog_subscription(&state, &live_at(5)));
        assert!(!has_pending_catalog_subscription(&state, &live_at(-1)));
        assert!(has_pending_catalog_subscription(&state, &live_at(6)));
    }
}
