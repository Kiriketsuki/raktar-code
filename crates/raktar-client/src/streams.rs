//! Connection subscription calls and stream events of the wire protocol.

use raktar_wire::{
    CatalogSnapshot, CatalogUpdate, ENVIRONMENT_STREAM, Envelope, EnvelopeKind,
    EnvironmentSnapshot, EnvironmentUpdate, ErrorPayload, Marker, SnapshotJoin, SnapshotJoiner,
    SubscribeRequest, ThreadSnapshot, ThreadUpdate, snapshot_part_from_payload,
};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::catalog_view::ProfileStamp;
use crate::connection::{ClientControl, ConnectionClient};
use crate::error::ClientError;

const CATALOG_STREAM: &str = "catalog";
const THREAD_STREAM: &str = "thread";
const SUBSCRIPTION_STOPPED_MESSAGE: &str = "the connection stopped before the subscription closed";
const BAD_CATALOG_MESSAGE: &str = "the catalog stream record is not valid";
const BAD_THREAD_MESSAGE: &str = "the thread stream record is not valid";
const BAD_ENVIRONMENT_MESSAGE: &str = "the environment stream record is not valid";
pub(crate) const BAD_SNAPSHOT_MESSAGE: &str = "the split snapshot is not valid";
const EMPTY_THREAD_ID_MESSAGE: &str = "the thread id is required";

/// One event from the catalog stream.
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogStreamEvent {
    Snapshot(CatalogSnapshot),
    Update(CatalogUpdate),
    Marker(Option<u64>),
    Error(ErrorPayload),
    Closed,
    Failed(ClientError),
}

/// One event from the thread update channel.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadStreamEvent {
    Snapshot(ThreadSnapshot),
    Update(ThreadUpdate),
    Marker,
    Error(ErrorPayload),
    Closed,
    Failed(ClientError),
}

/// One event from the environment profile stream.
#[derive(Debug, Clone, PartialEq)]
pub enum EnvironmentStreamEvent {
    Snapshot(Box<EnvironmentSnapshot>),
    Update(EnvironmentUpdate),
    Error(ErrorPayload),
    Closed,
    Failed(ClientError),
}

/// One open subscription receiver.
/// The event channel of a subscription is unbounded.
/// The reader must always drain it so that received events do not pile up without limit.
pub struct Subscription<T> {
    id: String,
    events: UnboundedReceiver<T>,
    controls: UnboundedSender<ClientControl>,
    profile_stamp: watch::Receiver<Option<ProfileStamp>>,
    active: bool,
}

impl<T> Subscription<T> {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Server version and migration head of the connection that owns this subscription.
    pub fn profile_stamp(&self) -> Option<ProfileStamp> {
        self.profile_stamp.borrow().clone()
    }

    /// Wait for the next stream event.
    pub async fn next(&mut self) -> Option<T> {
        self.events.recv().await
    }

    /// Ask the connection to unsubscribe and stop receiving events.
    pub fn unsubscribe(mut self) -> Result<(), ClientError> {
        self.active = false;
        self.controls
            .send(ClientControl::Unsubscribe {
                id: self.id.clone(),
            })
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))
    }
}

impl<T> Drop for Subscription<T> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.controls.send(ClientControl::Unsubscribe {
                id: self.id.clone(),
            });
        }
    }
}

/// What the subscription asks the server to stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamTarget {
    Catalog,
    Thread { thread_id: String },
    Environment,
}

/// Receiver side stored by a subscription.
pub(crate) enum SubscriptionSink {
    Catalog(UnboundedSender<CatalogStreamEvent>),
    Thread(UnboundedSender<ThreadStreamEvent>),
    Environment(UnboundedSender<EnvironmentStreamEvent>),
}

/// One subscription tracked by the connection loop.
pub(crate) struct SubscriptionEntry {
    pub(crate) id: String,
    pub(crate) target: StreamTarget,
    pub(crate) cursor: Option<u64>,
    pub(crate) stream_text: bool,
    pub(crate) sink: SubscriptionSink,
    profile_stamp: watch::Sender<Option<ProfileStamp>>,
    snapshot: SnapshotJoiner,
}

impl SubscriptionEntry {
    pub(crate) fn catalog(
        id: String,
        cursor: Option<u64>,
        sink: UnboundedSender<CatalogStreamEvent>,
    ) -> Self {
        let (profile_stamp, _) = watch::channel(None);
        Self {
            id,
            target: StreamTarget::Catalog,
            cursor,
            stream_text: false,
            sink: SubscriptionSink::Catalog(sink),
            profile_stamp,
            snapshot: SnapshotJoiner::new(),
        }
    }

    pub(crate) fn thread(
        id: String,
        thread_id: String,
        cursor: Option<u64>,
        stream_text: bool,
        sink: UnboundedSender<ThreadStreamEvent>,
    ) -> Self {
        let (profile_stamp, _) = watch::channel(None);
        Self {
            id,
            target: StreamTarget::Thread { thread_id },
            cursor,
            stream_text,
            sink: SubscriptionSink::Thread(sink),
            profile_stamp,
            snapshot: SnapshotJoiner::new(),
        }
    }

    pub(crate) fn environment(id: String, sink: UnboundedSender<EnvironmentStreamEvent>) -> Self {
        let (profile_stamp, _) = watch::channel(None);
        Self {
            id,
            target: StreamTarget::Environment,
            cursor: None,
            stream_text: false,
            sink: SubscriptionSink::Environment(sink),
            profile_stamp,
            snapshot: SnapshotJoiner::new(),
        }
    }

    pub(crate) fn profile_receiver(&self) -> watch::Receiver<Option<ProfileStamp>> {
        self.profile_stamp.subscribe()
    }

    pub(crate) fn set_profile_stamp(&self, stamp: Option<ProfileStamp>) {
        self.profile_stamp.send_replace(stamp);
    }

    pub(crate) fn stream_name(&self) -> &'static str {
        match self.target {
            StreamTarget::Catalog => CATALOG_STREAM,
            StreamTarget::Thread { .. } => THREAD_STREAM,
            StreamTarget::Environment => ENVIRONMENT_STREAM,
        }
    }

    pub(crate) fn request(&self) -> SubscribeRequest {
        match &self.target {
            StreamTarget::Catalog => SubscribeRequest {
                cursor: self.cursor,
                thread_id: None,
                stream_text: None,
                wait_for_marker: Some(true),
            },
            StreamTarget::Thread { thread_id } => SubscribeRequest {
                cursor: self.cursor,
                thread_id: Some(thread_id.clone()),
                stream_text: Some(self.stream_text),
                wait_for_marker: Some(true),
            },
            StreamTarget::Environment => SubscribeRequest::default(),
        }
    }
}

impl ConnectionClient {
    pub fn subscribe_catalog(
        &self,
        cursor: Option<u64>,
    ) -> Result<Subscription<CatalogStreamEvent>, ClientError> {
        let id = self.next_subscription_id();
        let (sender, events) = unbounded_channel();
        let entry = SubscriptionEntry::catalog(id.clone(), cursor, sender);
        let profile_stamp = entry.profile_receiver();
        self.controls
            .send(ClientControl::Subscribe(entry))
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))?;
        Ok(Subscription {
            id,
            events,
            controls: self.controls.clone(),
            profile_stamp,
            active: true,
        })
    }

    pub fn subscribe_thread(
        &self,
        thread_id: &str,
        cursor: Option<u64>,
        stream_text: bool,
    ) -> Result<Subscription<ThreadStreamEvent>, ClientError> {
        if thread_id.is_empty() {
            return Err(ClientError::input(EMPTY_THREAD_ID_MESSAGE));
        }
        let id = self.next_subscription_id();
        let (sender, events) = unbounded_channel();
        let entry = SubscriptionEntry::thread(
            id.clone(),
            thread_id.to_string(),
            cursor,
            stream_text,
            sender,
        );
        let profile_stamp = entry.profile_receiver();
        self.controls
            .send(ClientControl::Subscribe(entry))
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))?;
        Ok(Subscription {
            id,
            events,
            controls: self.controls.clone(),
            profile_stamp,
            active: true,
        })
    }

    pub fn subscribe_environment(
        &self,
    ) -> Result<Subscription<EnvironmentStreamEvent>, ClientError> {
        let id = self.next_subscription_id();
        let (sender, events) = unbounded_channel();
        let entry = SubscriptionEntry::environment(id.clone(), sender);
        let profile_stamp = entry.profile_receiver();
        self.controls
            .send(ClientControl::Subscribe(entry))
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))?;
        Ok(Subscription {
            id,
            events,
            controls: self.controls.clone(),
            profile_stamp,
            active: true,
        })
    }

    fn next_subscription_id(&self) -> String {
        let value = self
            .next_subscription
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("sub-{value}")
    }
}

/// Route one incoming envelope to its subscription.
pub(crate) fn route_envelope(entries: &mut Vec<SubscriptionEntry>, envelope: Envelope) {
    let Some(id) = envelope.id.as_deref() else {
        return;
    };
    let Some(position) = entries.iter().position(|entry| entry.id == id) else {
        return;
    };
    let Some(entry) = entries.get_mut(position) else {
        return;
    };
    let prepared = prepare_envelope(entry, envelope);
    match prepared {
        PreparedEnvelope::Pending => {}
        PreparedEnvelope::Ready(envelope) => {
            if !deliver_envelope(entry, envelope) && entries.len() > position {
                entries.remove(position);
            }
        }
        PreparedEnvelope::ProtocolError => {
            if entries.len() > position {
                let removed = entries.remove(position);
                fail_sink(removed.sink, BAD_SNAPSHOT_MESSAGE);
            }
        }
    }
}

enum PreparedEnvelope {
    Pending,
    Ready(Envelope),
    ProtocolError,
}

fn prepare_envelope(entry: &mut SubscriptionEntry, envelope: Envelope) -> PreparedEnvelope {
    if envelope.kind == EnvelopeKind::Error {
        return PreparedEnvelope::Ready(envelope);
    }
    if envelope.kind == EnvelopeKind::Snapshot {
        return prepare_snapshot(entry, envelope);
    }
    if entry.snapshot.is_joining() {
        return PreparedEnvelope::ProtocolError;
    }
    PreparedEnvelope::Ready(envelope)
}

fn prepare_snapshot(entry: &mut SubscriptionEntry, mut envelope: Envelope) -> PreparedEnvelope {
    let part = match snapshot_part_from_payload(&envelope.payload) {
        Ok(Some(part)) => part,
        Ok(None) => {
            if entry.snapshot.is_joining() {
                return PreparedEnvelope::ProtocolError;
            }
            return PreparedEnvelope::Ready(envelope);
        }
        Err(_) => return PreparedEnvelope::ProtocolError,
    };
    match entry.snapshot.accept(part) {
        Ok(SnapshotJoin::Pending) => PreparedEnvelope::Pending,
        Ok(SnapshotJoin::Complete(payload)) => {
            envelope.payload = payload;
            PreparedEnvelope::Ready(envelope)
        }
        Err(_) => PreparedEnvelope::ProtocolError,
    }
}

fn deliver_envelope(entry: &SubscriptionEntry, envelope: Envelope) -> bool {
    match &entry.sink {
        SubscriptionSink::Catalog(sink) => {
            let event = decode_catalog(envelope);
            let terminal = !matches!(
                event,
                CatalogStreamEvent::Snapshot(_)
                    | CatalogStreamEvent::Update(_)
                    | CatalogStreamEvent::Marker(_)
            );
            let delivered = sink.send(event).is_ok();
            !terminal && delivered
        }
        SubscriptionSink::Thread(sink) => {
            let event = decode_thread(envelope);
            let terminal = !matches!(
                event,
                ThreadStreamEvent::Snapshot(_)
                    | ThreadStreamEvent::Update(_)
                    | ThreadStreamEvent::Marker
            );
            let delivered = sink.send(event).is_ok();
            !terminal && delivered
        }
        SubscriptionSink::Environment(sink) => {
            let event = decode_environment(envelope);
            let terminal = !matches!(
                event,
                EnvironmentStreamEvent::Snapshot(_) | EnvironmentStreamEvent::Update(_)
            );
            let delivered = sink.send(event).is_ok();
            !terminal && delivered
        }
    }
}

fn fail_sink(sink: SubscriptionSink, message: &'static str) {
    match sink {
        SubscriptionSink::Catalog(sender) => {
            let _ = sender.send(CatalogStreamEvent::Failed(ClientError::protocol(message)));
        }
        SubscriptionSink::Thread(sender) => {
            let _ = sender.send(ThreadStreamEvent::Failed(ClientError::protocol(message)));
        }
        SubscriptionSink::Environment(sender) => {
            let _ = sender.send(EnvironmentStreamEvent::Failed(ClientError::protocol(
                message,
            )));
        }
    }
}

/// Remove one subscription and return it when present.
pub(crate) fn take_subscription(
    entries: &mut Vec<SubscriptionEntry>,
    id: &str,
) -> Option<SubscriptionEntry> {
    let position = entries.iter().position(|entry| entry.id == id)?;
    Some(entries.remove(position))
}

/// Tell one subscription receiver that its stream closed.
pub(crate) fn close_sink(sink: SubscriptionSink) {
    match sink {
        SubscriptionSink::Catalog(sender) => {
            let _ = sender.send(CatalogStreamEvent::Closed);
        }
        SubscriptionSink::Thread(sender) => {
            let _ = sender.send(ThreadStreamEvent::Closed);
        }
        SubscriptionSink::Environment(sender) => {
            let _ = sender.send(EnvironmentStreamEvent::Closed);
        }
    }
}

/// Close every subscription and tell each receiver that the stream closed.
pub(crate) fn close_all_subscriptions(entries: &mut Vec<SubscriptionEntry>) {
    for entry in entries.drain(..) {
        close_sink(entry.sink);
    }
}

fn decode_catalog(envelope: Envelope) -> CatalogStreamEvent {
    match envelope.kind {
        EnvelopeKind::Snapshot => parse::<CatalogSnapshot>(envelope.payload)
            .map_or_else(failed_catalog, CatalogStreamEvent::Snapshot),
        EnvelopeKind::Update => parse::<CatalogUpdate>(envelope.payload)
            .map_or_else(failed_catalog, CatalogStreamEvent::Update),
        EnvelopeKind::Marker => parse::<Marker>(envelope.payload)
            .map_or_else(failed_catalog, |marker| {
                CatalogStreamEvent::Marker(marker.cursor)
            }),
        EnvelopeKind::Error => parse::<ErrorPayload>(envelope.payload)
            .map_or_else(failed_catalog, CatalogStreamEvent::Error),
        _ => failed_catalog(),
    }
}

fn failed_catalog() -> CatalogStreamEvent {
    CatalogStreamEvent::Failed(ClientError::protocol(BAD_CATALOG_MESSAGE))
}

fn decode_thread(envelope: Envelope) -> ThreadStreamEvent {
    match envelope.kind {
        EnvelopeKind::Snapshot => parse::<ThreadSnapshot>(envelope.payload)
            .map_or_else(failed_thread, ThreadStreamEvent::Snapshot),
        EnvelopeKind::Update => parse::<ThreadUpdate>(envelope.payload)
            .map_or_else(failed_thread, ThreadStreamEvent::Update),
        EnvelopeKind::Marker => match parse::<Marker>(envelope.payload) {
            Some(_) => ThreadStreamEvent::Marker,
            None => failed_thread(),
        },
        EnvelopeKind::Error => parse::<ErrorPayload>(envelope.payload)
            .map_or_else(failed_thread, ThreadStreamEvent::Error),
        _ => failed_thread(),
    }
}

fn failed_thread() -> ThreadStreamEvent {
    ThreadStreamEvent::Failed(ClientError::protocol(BAD_THREAD_MESSAGE))
}

fn decode_environment(envelope: Envelope) -> EnvironmentStreamEvent {
    match envelope.kind {
        EnvelopeKind::Snapshot => parse::<EnvironmentSnapshot>(envelope.payload)
            .map_or_else(failed_environment, |snapshot| {
                EnvironmentStreamEvent::Snapshot(Box::new(snapshot))
            }),
        EnvelopeKind::Update => parse::<EnvironmentUpdate>(envelope.payload)
            .map_or_else(failed_environment, EnvironmentStreamEvent::Update),
        EnvelopeKind::Error => parse::<ErrorPayload>(envelope.payload)
            .map_or_else(failed_environment, EnvironmentStreamEvent::Error),
        _ => failed_environment(),
    }
}

fn failed_environment() -> EnvironmentStreamEvent {
    EnvironmentStreamEvent::Failed(ClientError::protocol(BAD_ENVIRONMENT_MESSAGE))
}

fn parse<T: serde::de::DeserializeOwned>(payload: Value) -> Option<T> {
    serde_json::from_value(payload).ok()
}

#[cfg(test)]
mod tests {
    use raktar_wire::{
        CatalogSnapshot, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, SnapshotSplitter,
    };
    use serde_json::json;
    use tokio::sync::mpsc::error::TryRecvError;
    use tokio::sync::mpsc::unbounded_channel;

    use super::{CatalogStreamEvent, SubscriptionEntry, ThreadStreamEvent, route_envelope};

    const SUBSCRIPTION_ID: &str = "sub";
    const SNAPSHOT_TEXT_BYTES: usize = 9 * 1024 * 1024;

    fn split_frames(envelope: &Envelope) -> Vec<Envelope> {
        let mut splitter = SnapshotSplitter::new(envelope)
            .expect("splitter")
            .expect("snapshot splits");
        let mut frames = Vec::new();
        while let Some(frame) = splitter.next_part().expect("part") {
            frames.push(frame);
        }
        frames
    }

    #[test]
    fn a42_b184_client_holds_split_snapshot_until_the_last_part() {
        let snapshot = CatalogSnapshot {
            cursor: 5,
            projects: vec![json!({
                "id": "project-1",
                "title": "x".repeat(SNAPSHOT_TEXT_BYTES)
            })],
            threads: Vec::new(),
            retired_threads: Vec::new(),
        };
        let envelope = Envelope::new(
            EnvelopeKind::Snapshot,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            serde_json::to_value(&snapshot).expect("snapshot value"),
        )
        .expect("snapshot envelope");
        let frames = split_frames(&envelope);
        assert!(frames.len() >= 2);
        let (sender, mut receiver) = unbounded_channel();
        let mut entries = vec![SubscriptionEntry::catalog(
            SUBSCRIPTION_ID.to_string(),
            None,
            sender,
        )];
        for (index, frame) in frames.iter().enumerate() {
            route_envelope(&mut entries, frame.clone());
            if index + 1 < frames.len() {
                assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
                assert_eq!(entries.len(), 1);
            }
        }
        let event = receiver.try_recv().expect("joined snapshot");
        assert!(matches!(
            event,
            CatalogStreamEvent::Snapshot(ref joined) if *joined == snapshot
        ));
        let marker = Envelope::new(
            EnvelopeKind::Marker,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            json!({}),
        )
        .expect("marker");
        route_envelope(&mut entries, marker);
        let event = receiver.try_recv().expect("marker event");
        assert_eq!(event, CatalogStreamEvent::Marker(None));
    }

    #[test]
    fn a42_b184_client_turns_bad_split_into_failed_event() {
        let (sender, mut receiver) = unbounded_channel();
        let mut entries = vec![SubscriptionEntry::catalog(
            SUBSCRIPTION_ID.to_string(),
            None,
            sender,
        )];
        let malformed = Envelope::new(
            EnvelopeKind::Snapshot,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            json!({"snapshot_part": {"index": 1, "count": 2, "chunk": "{}"}}),
        )
        .expect("malformed part");
        route_envelope(&mut entries, malformed);
        let event = receiver.try_recv().expect("failed event");
        assert!(matches!(event, CatalogStreamEvent::Failed(_)));
        assert!(entries.is_empty());
    }

    #[test]
    fn r1_catalog_error_frame_reaches_sink_and_removes_entry() {
        let (sender, mut receiver) = unbounded_channel();
        let mut entries = vec![SubscriptionEntry::catalog(
            SUBSCRIPTION_ID.to_string(),
            None,
            sender,
        )];
        let payload = json!({
            "tag": "internal-error",
            "message": "the subscription output window is full",
            "retryable": true,
            "details": {"reason": "window-full"}
        });
        let envelope = Envelope::new(
            EnvelopeKind::Error,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            payload,
        )
        .expect("error envelope");
        route_envelope(&mut entries, envelope);
        let event = receiver.try_recv().expect("error event");
        let CatalogStreamEvent::Error(error) = event else {
            panic!("expected catalog error event");
        };
        assert_eq!(error.tag, ErrorTag::InternalError);
        assert_eq!(
            error
                .details
                .as_ref()
                .and_then(|details| details.get("reason"))
                .and_then(|value| value.as_str()),
            Some("window-full")
        );
        assert!(entries.is_empty());
    }

    #[test]
    fn r1_thread_error_frame_reaches_sink_and_removes_entry() {
        let (sender, mut receiver) = unbounded_channel();
        let mut entries = vec![SubscriptionEntry::thread(
            SUBSCRIPTION_ID.to_string(),
            "thread-1".to_string(),
            None,
            false,
            sender,
        )];
        let payload = ErrorPayload::new(ErrorTag::NotFound, "the thread was not found");
        let envelope = Envelope::new(
            EnvelopeKind::Error,
            Some(SUBSCRIPTION_ID.to_string()),
            "thread",
            serde_json::to_value(payload).expect("error payload"),
        )
        .expect("error envelope");
        route_envelope(&mut entries, envelope);
        let event = receiver.try_recv().expect("error event");
        let ThreadStreamEvent::Error(error) = event else {
            panic!("expected thread error event");
        };
        assert_eq!(error.tag, ErrorTag::NotFound);
        assert!(entries.is_empty());
    }

    #[test]
    fn r1_record_that_does_not_decode_reaches_sink_as_failed() {
        let (sender, mut receiver) = unbounded_channel();
        let mut entries = vec![SubscriptionEntry::catalog(
            SUBSCRIPTION_ID.to_string(),
            None,
            sender,
        )];
        let malformed = Envelope::new(
            EnvelopeKind::Snapshot,
            Some(SUBSCRIPTION_ID.to_string()),
            "catalog",
            json!({"cursor": "bad"}),
        )
        .expect("malformed snapshot");
        route_envelope(&mut entries, malformed);
        let event = receiver.try_recv().expect("failed event");
        assert!(matches!(event, CatalogStreamEvent::Failed(_)));
        assert!(entries.is_empty());
    }
}
