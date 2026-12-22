//! Live event fan out, lag resync and subscription error frames.

use std::time::Duration;

use raktar_wire::{Envelope, ErrorPayload, ErrorTag};
use tokio::sync::mpsc;

use super::super::frames::{self, CATALOG_STREAM};
use super::catalog::{
    catalog_change_envelope, cursor_only_update_envelope, is_catalog_event, latest_sequence,
    send_catalog_snapshot,
};
use super::{CatalogSubscription, ERROR_OUTPUT_WINDOW_FULL, ERROR_STORE_READ, ERROR_UPDATE_ENCODE};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::logging::COMPONENT;

const SUBSCRIPTION_STALL_LIMIT: Duration = Duration::from_millis(100);

enum ForwardOutcome {
    Sent,
    Full,
    Closed,
}

enum LiveStep {
    Sent,
    Failed,
    Closed,
}

pub(super) async fn dispatch_live_event(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    live: LiveEvent,
) -> (Vec<CatalogSubscription>, bool) {
    let Ok(sequence) = u64::try_from(live.sequence) else {
        tracing::error!(
            component = COMPONENT,
            event = "live_event_sequence_invalid",
            error_tag = "internal-error",
            message = "committed event sequence is out of range"
        );
        return (subscriptions, false);
    };
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        if sequence <= subscription.cursor {
            kept.push(subscription);
            continue;
        }
        match forward_live_update(outbound, &subscription, sequence, &live).await {
            LiveStep::Sent => kept.push(CatalogSubscription {
                id: subscription.id,
                cursor: sequence,
            }),
            LiveStep::Failed => {}
            LiveStep::Closed => return (kept, false),
        }
    }
    (kept, true)
}

async fn forward_live_update(
    outbound: &mpsc::Sender<Envelope>,
    subscription: &CatalogSubscription,
    sequence: u64,
    live: &LiveEvent,
) -> LiveStep {
    let frame_result = if is_catalog_event(&live.event.stream) {
        catalog_change_envelope(&subscription.id, sequence, live.event.event_type.clone())
    } else {
        cursor_only_update_envelope(&subscription.id, sequence)
    };
    let Ok(frame) = frame_result else {
        return fail_subscription(outbound, &subscription.id, ERROR_UPDATE_ENCODE).await;
    };
    match forward_frame(outbound, frame).await {
        ForwardOutcome::Sent => LiveStep::Sent,
        ForwardOutcome::Closed => LiveStep::Closed,
        ForwardOutcome::Full => {
            fail_subscription(outbound, &subscription.id, ERROR_OUTPUT_WINDOW_FULL).await
        }
    }
}

async fn forward_frame(outbound: &mpsc::Sender<Envelope>, frame: Envelope) -> ForwardOutcome {
    match outbound.try_send(frame) {
        Ok(()) => ForwardOutcome::Sent,
        Err(mpsc::error::TrySendError::Closed(_)) => ForwardOutcome::Closed,
        Err(mpsc::error::TrySendError::Full(frame)) => {
            match tokio::time::timeout(SUBSCRIPTION_STALL_LIMIT, outbound.send(frame)).await {
                Ok(Ok(())) => ForwardOutcome::Sent,
                Ok(Err(_)) => ForwardOutcome::Closed,
                Err(_) => ForwardOutcome::Full,
            }
        }
    }
}

async fn fail_subscription(
    outbound: &mpsc::Sender<Envelope>,
    id: &str,
    message: &'static str,
) -> LiveStep {
    let payload = internal_error(message);
    let alive = send_error_to(outbound, Some(id.to_string()), CATALOG_STREAM, payload).await;
    if alive {
        LiveStep::Failed
    } else {
        LiveStep::Closed
    }
}

pub(super) async fn resync_catalog(
    commands: &CommandHandle,
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
) -> (Vec<CatalogSubscription>, bool) {
    let cursor = match latest_sequence(commands).await {
        Ok(cursor) => cursor,
        Err(()) => {
            tracing::error!(
                component = COMPONENT,
                event = "stream_resync_read_failed",
                error_tag = "internal-error",
                message = ERROR_STORE_READ
            );
            return (subscriptions, false);
        }
    };
    resync_with_cursor(outbound, subscriptions, cursor).await
}

pub(super) async fn resync_with_cursor(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    cursor: u64,
) -> (Vec<CatalogSubscription>, bool) {
    let mut kept = Vec::with_capacity(subscriptions.len());
    for subscription in subscriptions {
        if !send_catalog_snapshot(outbound, &subscription.id, cursor).await {
            return (kept, false);
        }
        kept.push(CatalogSubscription {
            id: subscription.id,
            cursor,
        });
    }
    (kept, true)
}

pub(super) async fn send_error_to(
    outbound: &mpsc::Sender<Envelope>,
    id: Option<String>,
    name: &str,
    payload: ErrorPayload,
) -> bool {
    let Some(frame) = frames::error_frame(id, name, &payload) else {
        tracing::error!(
            component = COMPONENT,
            event = "socket_error_encode_failed",
            error_tag = "internal-error",
            message = "could not encode an error frame"
        );
        return false;
    };
    outbound.send(frame).await.is_ok()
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
