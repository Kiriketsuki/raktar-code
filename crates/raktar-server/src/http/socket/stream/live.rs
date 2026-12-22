//! Live event fan out, lag resync and subscription error frames.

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
        let frame_result = if is_catalog_event(&live.event.stream) {
            catalog_change_envelope(&subscription.id, sequence, live.event.event_type.clone())
        } else {
            cursor_only_update_envelope(&subscription.id, sequence)
        };
        let Ok(frame) = frame_result else {
            let payload = internal_error(ERROR_UPDATE_ENCODE);
            if !send_error_to(outbound, Some(subscription.id), CATALOG_STREAM, payload).await {
                return (kept, false);
            }
            continue;
        };
        match outbound.try_send(frame) {
            Ok(()) => kept.push(CatalogSubscription {
                id: subscription.id,
                cursor: sequence,
            }),
            Err(mpsc::error::TrySendError::Full(_)) => {
                let payload = internal_error(ERROR_OUTPUT_WINDOW_FULL);
                if !send_error_to(outbound, Some(subscription.id), CATALOG_STREAM, payload).await {
                    return (kept, false);
                }
            }
            Err(mpsc::error::TrySendError::Closed(_)) => return (kept, false),
        }
    }
    (kept, true)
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

fn internal_error(message: &'static str) -> ErrorPayload {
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
