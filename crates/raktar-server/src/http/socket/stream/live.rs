//! Live event fan out, lag resync and subscription error frames.

use raktar_wire::{ErrorPayload, ErrorTag};

use super::super::frames::CATALOG_STREAM;
use super::super::window::WindowPush;
use super::catalog::{
    catalog_change_envelope, catalog_marker_frame, catalog_snapshot_frame,
    cursor_only_update_envelope, is_catalog_event, latest_sequence,
};
use super::{
    CatalogSubscription, ERROR_OUTPUT_WINDOW_FULL, ERROR_STORE_READ, ERROR_UPDATE_ENCODE,
    StreamState, error_frame,
};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

const ERROR_FRAME_OVERFLOW_MESSAGE: &str = "the subscription error frame exceeds the output window";

enum LiveStep {
    Sent(CatalogSubscription),
    Failed(CatalogSubscription),
    Closed,
}

pub(super) fn dispatch_live_event(mut state: StreamState, live: LiveEvent) -> (StreamState, bool) {
    let Ok(sequence) = u64::try_from(live.sequence) else {
        tracing::error!(
            component = COMPONENT,
            event = "live_event_sequence_invalid",
            error_tag = "internal-error",
            message = "committed event sequence is out of range"
        );
        return (state, false);
    };
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        if !subscription.active || sequence <= subscription.cursor {
            kept.push(subscription);
            continue;
        }
        match forward_live_update(subscription, sequence, &live) {
            LiveStep::Sent(next) | LiveStep::Failed(next) => kept.push(next),
            LiveStep::Closed => {
                state.subscriptions = kept;
                return (state, false);
            }
        }
    }
    state.subscriptions = kept;
    (state, true)
}

fn forward_live_update(
    mut subscription: CatalogSubscription,
    sequence: u64,
    live: &LiveEvent,
) -> LiveStep {
    let frame_result = if is_catalog_event(&live.event.stream) {
        catalog_change_envelope(&subscription.id, sequence, live.event.event_type.clone())
    } else {
        cursor_only_update_envelope(&subscription.id, sequence)
    };
    let Ok(frame) = frame_result else {
        return fail_live_subscription(subscription, ERROR_UPDATE_ENCODE);
    };
    match subscription.window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => {
            subscription.cursor = sequence;
            LiveStep::Sent(subscription)
        }
        WindowPush::Overflow => fail_live_subscription(subscription, ERROR_OUTPUT_WINDOW_FULL),
    }
}

fn fail_live_subscription(
    mut subscription: CatalogSubscription,
    message: &'static str,
) -> LiveStep {
    let payload = internal_error(message);
    let Some(frame) = error_frame(Some(subscription.id.clone()), CATALOG_STREAM, &payload) else {
        return LiveStep::Closed;
    };
    subscription.window.clear();
    match subscription.window.push(frame) {
        WindowPush::Queued | WindowPush::StaleRow => {
            subscription.active = false;
            LiveStep::Failed(subscription)
        }
        WindowPush::Overflow => {
            tracing::error!(
                component = COMPONENT,
                event = "subscription_error_frame_dropped",
                error_tag = "internal-error",
                message = ERROR_FRAME_OVERFLOW_MESSAGE
            );
            LiveStep::Closed
        }
    }
}

pub(super) async fn resync_catalog(
    commands: &CommandHandle,
    state: StreamState,
) -> (StreamState, bool) {
    let cursor = match latest_sequence(commands).await {
        Ok(cursor) => cursor,
        Err(()) => {
            tracing::error!(
                component = COMPONENT,
                event = "stream_resync_read_failed",
                error_tag = "internal-error",
                message = ERROR_STORE_READ
            );
            return (state, false);
        }
    };
    resync_with_cursor(state, cursor)
}

pub(super) fn resync_with_cursor(mut state: StreamState, cursor: u64) -> (StreamState, bool) {
    let subscriptions = std::mem::take(&mut state.subscriptions);
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        if !subscription.active {
            kept.push(subscription);
            continue;
        }
        match resync_subscription(subscription, cursor) {
            LiveStep::Sent(next) | LiveStep::Failed(next) => kept.push(next),
            LiveStep::Closed => {
                state.subscriptions = kept;
                return (state, false);
            }
        }
    }
    state.subscriptions = kept;
    (state, true)
}

fn resync_subscription(mut subscription: CatalogSubscription, cursor: u64) -> LiveStep {
    let Some(frame) = catalog_snapshot_frame(&subscription.id, cursor) else {
        return fail_live_subscription(subscription, ERROR_UPDATE_ENCODE);
    };
    let marker = if subscription.wait_for_marker {
        match catalog_marker_frame(&subscription.id, None) {
            Some(frame) => Some(frame),
            None => return fail_live_subscription(subscription, ERROR_UPDATE_ENCODE),
        }
    } else {
        None
    };
    subscription.window.clear();
    for frame in std::iter::once(frame).chain(marker) {
        match subscription.window.push(frame) {
            WindowPush::Queued | WindowPush::StaleRow => {}
            WindowPush::Overflow => {
                return fail_live_subscription(subscription, ERROR_OUTPUT_WINDOW_FULL);
            }
        }
    }
    subscription.cursor = cursor;
    LiveStep::Sent(subscription)
}

pub(super) fn internal_error(message: &'static str) -> ErrorPayload {
    ErrorPayload::new(ErrorTag::InternalError, message)
}

pub(super) fn log_lagged(skipped: u64) {
    tracing::debug!(
        component = COMPONENT,
        event = "stream_lagged",
        skipped = skipped,
        message = "subscription stream lagged behind committed events"
    );
}
