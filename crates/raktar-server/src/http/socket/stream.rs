//! Per socket stream task for subscriptions, replay and live updates.

use raktar_wire::{Envelope, ErrorPayload, ErrorTag};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};

use super::super::respond::{self, REASON_INVALID_CURSOR, REASON_UNKNOWN_THREAD};
use super::super::session::{SCOPE_STATE_READ, SessionAccess};
use super::frames::{CATALOG_STREAM, THREAD_STREAM};
use crate::command_task::{CommandHandle, LiveEvent};

mod catalog;
mod live;

use catalog::subscribe_catalog;
use live::{dispatch_live_event, resync_catalog, send_error_to};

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

fn log_lagged(skipped: u64) {
    live::log_lagged(skipped);
}

#[cfg(test)]
mod tests {
    use super::super::frames::SOCKET_OUTBOUND_CAPACITY;
    use super::CatalogSubscription;
    use super::catalog::{ReplayError, build_catalog_replay};
    use super::live::{dispatch_live_event, resync_with_cursor};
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

    #[tokio::test]
    async fn b1_commit_more_events_than_window_keeps_a_healthy_subscription() {
        let events = SOCKET_OUTBOUND_CAPACITY + 1;
        let (outbound, mut receiver) = mpsc::channel(SOCKET_OUTBOUND_CAPACITY);
        let reader = tokio::spawn(async move {
            let mut frames = Vec::new();
            while let Some(frame) = receiver.recv().await {
                frames.push(frame);
            }
            frames
        });
        let mut subscriptions = vec![CatalogSubscription {
            id: "sub".to_string(),
            cursor: 0,
        }];
        for sequence in 1..=events {
            let live = catalog_live(i64::try_from(sequence).expect("sequence"));
            let (next, alive) = dispatch_live_event(&outbound, subscriptions, live).await;
            subscriptions = next;
            assert!(alive);
            assert_eq!(
                subscriptions.len(),
                1,
                "healthy subscription failed at event {sequence}"
            );
        }
        drop(outbound);
        let frames = reader.await.expect("reader task");
        assert_eq!(frames.len(), events);
        assert!(
            frames
                .iter()
                .all(|frame| frame.kind == EnvelopeKind::Update)
        );
        assert_eq!(
            subscriptions[0].cursor,
            u64::try_from(events).expect("cursor")
        );
    }
}
