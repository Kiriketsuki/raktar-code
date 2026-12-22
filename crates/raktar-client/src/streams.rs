//! Connection subscription calls and stream events of the wire protocol.

use raktar_wire::{
    CatalogSnapshot, CatalogUpdate, Envelope, EnvelopeKind, ErrorPayload, Marker, SubscribeRequest,
    ThreadSnapshot, ThreadUpdate,
};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::connection::{ClientControl, ConnectionClient};
use crate::error::ClientError;

const CATALOG_STREAM: &str = "catalog";
const THREAD_STREAM: &str = "thread";
const SUBSCRIPTION_STOPPED_MESSAGE: &str = "the connection stopped before the subscription closed";
const BAD_CATALOG_MESSAGE: &str = "the catalog stream record is not valid";
const BAD_THREAD_MESSAGE: &str = "the thread stream record is not valid";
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

/// One open subscription receiver.
pub struct Subscription<T> {
    id: String,
    events: UnboundedReceiver<T>,
    controls: UnboundedSender<ClientControl>,
}

impl<T> Subscription<T> {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Wait for the next stream event.
    pub async fn next(&mut self) -> Option<T> {
        self.events.recv().await
    }

    /// Ask the connection to unsubscribe and stop receiving events.
    pub fn unsubscribe(self) -> Result<(), ClientError> {
        let id = self.id;
        let controls = self.controls;
        controls
            .send(ClientControl::Unsubscribe { id })
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))
    }
}

/// What the subscription asks the server to stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamTarget {
    Catalog,
    Thread { thread_id: String },
}

/// Receiver side stored by a subscription.
pub(crate) enum SubscriptionSink {
    Catalog(UnboundedSender<CatalogStreamEvent>),
    Thread(UnboundedSender<ThreadStreamEvent>),
}

/// One subscription tracked by the connection loop.
pub(crate) struct SubscriptionEntry {
    pub(crate) id: String,
    pub(crate) target: StreamTarget,
    pub(crate) cursor: Option<u64>,
    pub(crate) stream_text: bool,
    pub(crate) sink: SubscriptionSink,
}

impl SubscriptionEntry {
    pub(crate) fn catalog(
        id: String,
        cursor: Option<u64>,
        sink: UnboundedSender<CatalogStreamEvent>,
    ) -> Self {
        Self {
            id,
            target: StreamTarget::Catalog,
            cursor,
            stream_text: false,
            sink: SubscriptionSink::Catalog(sink),
        }
    }

    pub(crate) fn thread(
        id: String,
        thread_id: String,
        cursor: Option<u64>,
        stream_text: bool,
        sink: UnboundedSender<ThreadStreamEvent>,
    ) -> Self {
        Self {
            id,
            target: StreamTarget::Thread { thread_id },
            cursor,
            stream_text,
            sink: SubscriptionSink::Thread(sink),
        }
    }

    pub(crate) fn stream_name(&self) -> &'static str {
        match self.target {
            StreamTarget::Catalog => CATALOG_STREAM,
            StreamTarget::Thread { .. } => THREAD_STREAM,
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
        self.controls
            .send(ClientControl::Subscribe(entry))
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))?;
        Ok(Subscription {
            id,
            events,
            controls: self.controls.clone(),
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
        self.controls
            .send(ClientControl::Subscribe(entry))
            .map_err(|_| ClientError::runtime(SUBSCRIPTION_STOPPED_MESSAGE))?;
        Ok(Subscription {
            id,
            events,
            controls: self.controls.clone(),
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
    let Some(entry) = entries.get(position) else {
        return;
    };
    let (remove, delivered) = match &entry.sink {
        SubscriptionSink::Catalog(sink) => {
            let event = decode_catalog(envelope);
            let terminal = !matches!(
                event,
                CatalogStreamEvent::Snapshot(_)
                    | CatalogStreamEvent::Update(_)
                    | CatalogStreamEvent::Marker(_)
            );
            (terminal, sink.send(event).is_ok())
        }
        SubscriptionSink::Thread(sink) => {
            let event = decode_thread(envelope);
            let terminal = !matches!(
                event,
                ThreadStreamEvent::Snapshot(_)
                    | ThreadStreamEvent::Update(_)
                    | ThreadStreamEvent::Marker
            );
            (terminal, sink.send(event).is_ok())
        }
    };
    if remove || !delivered {
        entries.remove(position);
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

fn parse<T: serde::de::DeserializeOwned>(payload: Value) -> Option<T> {
    serde_json::from_value(payload).ok()
}
