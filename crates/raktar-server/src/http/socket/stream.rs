//! Per socket stream task for subscriptions, replay and live updates.

use raktar_store::{EventFilter, StoredEvent};
use raktar_wire::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, CatalogChange, CatalogSnapshot,
    CatalogUpdate, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, encode_socket,
};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};

use super::super::respond::{self, REASON_INVALID_CURSOR, REASON_UNKNOWN_THREAD};
use super::super::session::{SCOPE_STATE_READ, SessionAccess};
use super::frames::{self, CATALOG_STREAM, THREAD_STREAM};
use crate::command_task::{CommandHandle, ENVIRONMENT_STREAM_PREFIX, LiveEvent};
use crate::logging::COMPONENT;

const ERROR_STORE_READ: &str = "the subscription could not read the event log";
const ERROR_UPDATE_ENCODE: &str = "could not encode a subscription update";
const ERROR_OUTPUT_WINDOW_FULL: &str = "the subscription output window is full";
const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const REPLAY_COUNT_EXTRA: usize = 1;
const SUBSCRIPTION_VEC_EXTRA: usize = 1;

pub(super) struct SubscribeRequest {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) payload: Value,
    pub(super) access: SessionAccess,
}

pub(super) enum StreamCommand {
    Subscribe(SubscribeRequest),
    Unsubscribe { id: Option<String> },
}

struct CatalogSubscription {
    id: String,
    cursor: u64,
}

enum SubscriptionPlan {
    Catalog { id: String, cursor: Option<u64> },
    UnknownThread,
}

#[derive(Debug)]
enum ReplayError {
    SnapshotFallback,
    Internal,
}

struct CatalogReplay {
    frames: Vec<Envelope>,
    cursor: u64,
}

pub(super) async fn run_stream_task(
    commands: CommandHandle,
    mut events: broadcast::Receiver<LiveEvent>,
    mut control: mpsc::Receiver<StreamCommand>,
    outbound: mpsc::Sender<Envelope>,
) {
    let mut subscriptions: Vec<CatalogSubscription> = Vec::new();
    loop {
        let (next, alive) = tokio::select! {
            command = control.recv() => match command {
                Some(command) => handle_control(&commands, &outbound, subscriptions, command).await,
                None => return,
            },
            event = events.recv() => match event {
                Ok(live) => dispatch_live_event(&outbound, subscriptions, live).await,
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    log_lagged(skipped);
                    resync_catalog(&commands, &outbound, subscriptions).await
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        };
        subscriptions = next;
        if !alive {
            return;
        }
    }
}

async fn handle_control(
    commands: &CommandHandle,
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    command: StreamCommand,
) -> (Vec<CatalogSubscription>, bool) {
    match command {
        StreamCommand::Subscribe(request) => {
            handle_subscribe(commands, outbound, subscriptions, request).await
        }
        StreamCommand::Unsubscribe { id } => {
            let next = subscriptions
                .into_iter()
                .filter(|subscription| Some(subscription.id.as_str()) != id.as_deref())
                .collect();
            (next, true)
        }
    }
}

async fn handle_subscribe(
    commands: &CommandHandle,
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    request: SubscribeRequest,
) -> (Vec<CatalogSubscription>, bool) {
    let plan = match plan_subscription(&request, &subscriptions) {
        Ok(plan) => plan,
        Err(payload) => {
            let alive = send_error_to(outbound, request.id, &request.name, payload).await;
            return (subscriptions, alive);
        }
    };
    match plan {
        SubscriptionPlan::UnknownThread => {
            let payload = respond::reason_payload(
                ErrorTag::NotFound,
                UNKNOWN_THREAD_MESSAGE,
                REASON_UNKNOWN_THREAD,
            );
            let alive = send_error_to(outbound, request.id, &request.name, payload).await;
            (subscriptions, alive)
        }
        SubscriptionPlan::Catalog { id, cursor } => {
            subscribe_catalog(commands, outbound, subscriptions, id, cursor).await
        }
    }
}

fn plan_subscription(
    request: &SubscribeRequest,
    subscriptions: &[CatalogSubscription],
) -> Result<SubscriptionPlan, ErrorPayload> {
    let Some(id) = request.id.as_deref().filter(|id| !id.is_empty()) else {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is missing",
        ));
    };
    if request.name != CATALOG_STREAM && request.name != THREAD_STREAM {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "unknown subscription stream",
        ));
    }
    if !request.access.has_scope(SCOPE_STATE_READ) {
        return Err(respond::scope_denied_payload(SCOPE_STATE_READ));
    }
    let cursor = parse_subscribe_cursor(&request.payload)?;
    parse_optional_bool(&request.payload, "stream_text")?;
    if request.name == THREAD_STREAM {
        parse_thread_id(&request.payload)?;
    }
    if subscriptions
        .iter()
        .any(|subscription| subscription.id == id)
    {
        return Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscription id is already in use",
        ));
    }
    if request.name == THREAD_STREAM {
        return Ok(SubscriptionPlan::UnknownThread);
    }
    Ok(SubscriptionPlan::Catalog {
        id: id.to_string(),
        cursor,
    })
}

fn parse_subscribe_cursor(payload: &Value) -> Result<Option<u64>, ErrorPayload> {
    let Some(value) = payload.get("cursor") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    match value.as_u64() {
        Some(cursor) => Ok(Some(cursor)),
        None => Err(respond::reason_payload(
            ErrorTag::InvalidRequest,
            "the cursor is not valid",
            REASON_INVALID_CURSOR,
        )),
    }
}

fn parse_optional_bool(payload: &Value, field: &str) -> Result<(), ErrorPayload> {
    match payload.get(field) {
        None | Some(Value::Null) | Some(Value::Bool(_)) => Ok(()),
        Some(_) => Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the subscribe payload is not valid",
        )),
    }
}

fn parse_thread_id(payload: &Value) -> Result<(), ErrorPayload> {
    match payload.get("thread_id") {
        Some(Value::String(_)) => Ok(()),
        _ => Err(ErrorPayload::new(
            ErrorTag::InvalidRequest,
            "the thread id is missing",
        )),
    }
}

async fn subscribe_catalog(
    commands: &CommandHandle,
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: Option<u64>,
) -> (Vec<CatalogSubscription>, bool) {
    let latest = match latest_sequence(commands).await {
        Ok(latest) => latest,
        Err(()) => {
            return fail_subscribe(
                outbound,
                subscriptions,
                &id,
                internal_error(ERROR_STORE_READ),
            )
            .await;
        }
    };
    let Some(cursor) = cursor else {
        return open_catalog_with_snapshot(outbound, subscriptions, id, latest).await;
    };
    if cursor > latest {
        return open_catalog_with_snapshot(outbound, subscriptions, id, latest).await;
    }
    match replay_catalog(commands, &id, cursor, latest).await {
        Ok(replay) => send_replay_and_register(outbound, subscriptions, id, replay).await,
        Err(ReplayError::SnapshotFallback) => {
            open_catalog_with_snapshot(outbound, subscriptions, id, latest).await
        }
        Err(ReplayError::Internal) => {
            fail_subscribe(
                outbound,
                subscriptions,
                &id,
                internal_error(ERROR_STORE_READ),
            )
            .await
        }
    }
}

async fn latest_sequence(commands: &CommandHandle) -> Result<u64, ()> {
    let latest = commands.latest_sequence().await.map_err(|_| ())?;
    u64::try_from(latest).map_err(|_| ())
}

async fn open_catalog_with_snapshot(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: u64,
) -> (Vec<CatalogSubscription>, bool) {
    if !send_catalog_snapshot(outbound, &id, cursor).await {
        return (subscriptions, false);
    }
    let next = with_subscription(subscriptions, id, cursor);
    (next, true)
}

async fn send_replay_and_register(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    replay: CatalogReplay,
) -> (Vec<CatalogSubscription>, bool) {
    for frame in replay.frames {
        if outbound.send(frame).await.is_err() {
            return (subscriptions, false);
        }
    }
    let next = with_subscription(subscriptions, id, replay.cursor);
    (next, true)
}

fn with_subscription(
    subscriptions: Vec<CatalogSubscription>,
    id: String,
    cursor: u64,
) -> Vec<CatalogSubscription> {
    let mut next = Vec::with_capacity(subscriptions.len().saturating_add(SUBSCRIPTION_VEC_EXTRA));
    next.extend(subscriptions);
    next.push(CatalogSubscription { id, cursor });
    next
}

async fn send_catalog_snapshot(outbound: &mpsc::Sender<Envelope>, id: &str, cursor: u64) -> bool {
    let snapshot = CatalogSnapshot {
        cursor,
        projects: Vec::new(),
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let Some(frame) = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        CATALOG_STREAM,
        &snapshot,
    ) else {
        tracing::error!(
            component = COMPONENT,
            event = "catalog_snapshot_encode_failed",
            error_tag = "internal-error",
            message = ERROR_UPDATE_ENCODE
        );
        return false;
    };
    outbound.send(frame).await.is_ok()
}

async fn replay_catalog(
    commands: &CommandHandle,
    id: &str,
    cursor: u64,
    latest: u64,
) -> Result<CatalogReplay, ReplayError> {
    let start = i64::try_from(cursor).map_err(|_| ReplayError::Internal)?;
    let end = i64::try_from(latest).map_err(|_| ReplayError::Internal)?;
    let limit = u32::try_from(CATALOG_REPLAY_MAX_EVENTS.saturating_add(REPLAY_COUNT_EXTRA))
        .map_err(|_| ReplayError::Internal)?;
    let filter = EventFilter {
        start,
        end: Some(end),
        stream: None,
        event_type: None,
        command_id: None,
        limit: Some(limit),
    };
    let events = commands
        .read_events(filter)
        .await
        .map_err(|_| ReplayError::Internal)?;
    if events.len() > CATALOG_REPLAY_MAX_EVENTS {
        return Err(ReplayError::SnapshotFallback);
    }
    build_catalog_replay(id, cursor, &events)
}

fn build_catalog_replay(
    id: &str,
    cursor: u64,
    events: &[StoredEvent],
) -> Result<CatalogReplay, ReplayError> {
    let mut frames = Vec::with_capacity(events.len());
    let mut total_bytes = 0_usize;
    let mut last_cursor = cursor;
    for stored in events {
        let event_cursor = u64::try_from(stored.seq).map_err(|_| ReplayError::Internal)?;
        let frame = stored_update_envelope(id, stored, event_cursor)?;
        let bytes = encode_socket(&frame)
            .map_err(|_| ReplayError::Internal)?
            .len();
        total_bytes = total_bytes
            .checked_add(bytes)
            .ok_or(ReplayError::SnapshotFallback)?;
        if total_bytes > CATALOG_REPLAY_MAX_BYTES {
            return Err(ReplayError::SnapshotFallback);
        }
        frames.push(frame);
        last_cursor = event_cursor;
    }
    Ok(CatalogReplay {
        frames,
        cursor: last_cursor,
    })
}

fn stored_update_envelope(
    id: &str,
    stored: &StoredEvent,
    cursor: u64,
) -> Result<Envelope, ReplayError> {
    if is_catalog_event(&stored.stream) {
        catalog_change_envelope(id, cursor, stored.event_type.clone())
    } else {
        cursor_only_update_envelope(id, cursor)
    }
}

fn is_catalog_event(stream: &str) -> bool {
    !stream.starts_with(ENVIRONMENT_STREAM_PREFIX)
}

fn cursor_only_update_envelope(id: &str, cursor: u64) -> Result<Envelope, ReplayError> {
    catalog_update_envelope(id, cursor, None)
}

fn catalog_change_envelope(
    id: &str,
    cursor: u64,
    change_type: String,
) -> Result<Envelope, ReplayError> {
    catalog_update_envelope(id, cursor, Some(catalog_change(change_type)))
}

fn catalog_update_envelope(
    id: &str,
    cursor: u64,
    change: Option<CatalogChange>,
) -> Result<Envelope, ReplayError> {
    let update = CatalogUpdate { cursor, change };
    frames::record_frame(
        EnvelopeKind::Update,
        Some(id.to_string()),
        CATALOG_STREAM,
        &update,
    )
    .ok_or(ReplayError::Internal)
}

async fn dispatch_live_event(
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

fn catalog_change(change_type: String) -> CatalogChange {
    CatalogChange {
        change_type,
        location: None,
        record: None,
        id: None,
    }
}

async fn resync_catalog(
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

async fn resync_with_cursor(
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

async fn fail_subscribe(
    outbound: &mpsc::Sender<Envelope>,
    subscriptions: Vec<CatalogSubscription>,
    id: &str,
    payload: ErrorPayload,
) -> (Vec<CatalogSubscription>, bool) {
    let alive = send_error_to(outbound, Some(id.to_string()), CATALOG_STREAM, payload).await;
    (subscriptions, alive)
}

async fn send_error_to(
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

fn log_lagged(skipped: u64) {
    tracing::debug!(
        component = COMPONENT,
        event = "stream_lagged",
        skipped = skipped,
        message = "subscription stream lagged behind committed events"
    );
}

#[cfg(test)]
mod tests {
    use super::{
        CatalogSubscription, ReplayError, build_catalog_replay, dispatch_live_event,
        resync_with_cursor,
    };
    use crate::command_task::LiveEvent;
    use raktar_messages::{Event, Value};
    use raktar_store::StoredEvent;
    use raktar_wire::{CATALOG_REPLAY_MAX_BYTES, EnvelopeKind};
    use serde_json::json;
    use tokio::sync::mpsc;

    const NON_CATALOG_STREAM: &str = "environment:test";
    const CATALOG_STREAM: &str = "thread:test";
    const NON_CATALOG_TYPE: &str = "environment.display_name_set";
    const BIG_EVENT_TYPE_BYTES: usize = 4_500_000;

    fn stored(seq: i64, stream: &str, event_type: String) -> StoredEvent {
        StoredEvent {
            seq,
            event_id: format!("event-{seq}"),
            command_id: None,
            stream: stream.to_string(),
            stream_position: 1,
            event_type,
            occurred_at: 0,
            run_id: None,
            turn_step_id: None,
            payload: String::new(),
            schema_version: 1,
        }
    }

    fn catalog_live(sequence: i64) -> LiveEvent {
        LiveEvent {
            sequence,
            event: Event {
                event_sequence: 0,
                event_id: format!("event-{sequence}"),
                command_id: None,
                stream: CATALOG_STREAM.to_string(),
                stream_position: 1,
                event_type: "thread.changed".to_string(),
                occurred_at: "2027-01-01T00:00:00Z".to_string(),
                run_id: None,
                turn_step_id: None,
                payload: Value::Record(Vec::new()),
            },
        }
    }

    #[test]
    fn non_catalog_event_replays_as_a_cursor_only_update() {
        let events = [stored(4, NON_CATALOG_STREAM, NON_CATALOG_TYPE.to_string())];
        let replay = build_catalog_replay("sub", 3, &events).expect("replay");
        assert_eq!(replay.cursor, 4);
        assert_eq!(replay.frames.len(), 1);
        let frame = &replay.frames[0];
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.payload, json!({"cursor": 4}));
    }

    #[test]
    fn catalog_replay_over_the_byte_bound_falls_back_to_a_snapshot() {
        let big_type = "a".repeat(BIG_EVENT_TYPE_BYTES);
        let events = [
            stored(1, CATALOG_STREAM, big_type.clone()),
            stored(2, CATALOG_STREAM, big_type),
        ];
        assert!(BIG_EVENT_TYPE_BYTES * events.len() > CATALOG_REPLAY_MAX_BYTES);
        assert!(matches!(
            build_catalog_replay("sub", 0, &events),
            Err(ReplayError::SnapshotFallback)
        ));
    }

    #[tokio::test]
    async fn resync_after_lag_uses_latest_cursor_without_duplicate_update() {
        let (outbound, mut frames) = mpsc::channel(4);
        let subscriptions = vec![CatalogSubscription {
            id: "sub".to_string(),
            cursor: 2,
        }];
        let (subscriptions, alive) = resync_with_cursor(&outbound, subscriptions, 5).await;
        assert!(alive);
        let snapshot = frames.recv().await.expect("snapshot frame");
        assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
        assert_eq!(
            snapshot.payload,
            json!({"cursor": 5, "projects": [], "threads": [], "retired_threads": []})
        );
        assert_eq!(subscriptions[0].cursor, 5);

        let (subscriptions, alive) =
            dispatch_live_event(&outbound, subscriptions, catalog_live(5)).await;
        assert!(alive);
        assert!(matches!(
            frames.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        assert_eq!(subscriptions[0].cursor, 5);

        let (_, alive) = dispatch_live_event(&outbound, subscriptions, catalog_live(6)).await;
        assert!(alive);
        let update = frames.recv().await.expect("update frame");
        assert_eq!(update.kind, EnvelopeKind::Update);
        assert_eq!(update.payload["cursor"], 6);
    }
}
