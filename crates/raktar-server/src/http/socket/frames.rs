//! Socket frame constants and raktar-wire envelope helpers.

use axum::extract::ws::Message;
use raktar_wire::{Envelope, EnvelopeKind, ErrorPayload, WireFailure, encode_socket};
use serde::Serialize;

pub(super) const SOCKET_NAME: &str = "socket";
pub(super) const CATALOG_STREAM: &str = "catalog";
pub(super) const THREAD_STREAM: &str = "thread";
/// Frames queued from the stream task to the socket writer of one socket.
/// 8 frames keep the memory of one socket small while its writer drains the window.
/// A full window waits up to the subscription stall limit before it fails a subscription.
pub(super) const SOCKET_OUTBOUND_CAPACITY: usize = 8;
pub(super) const STREAM_COMMAND_CAPACITY: usize = 16;

pub(super) fn error_frame(
    id: Option<String>,
    name: &str,
    payload: &ErrorPayload,
) -> Option<Envelope> {
    let value = serde_json::to_value(payload).ok()?;
    Envelope::new(EnvelopeKind::Error, id, name, value).ok()
}

pub(super) fn record_frame<T: Serialize>(
    kind: EnvelopeKind,
    id: Option<String>,
    name: &str,
    record: &T,
) -> Option<Envelope> {
    let value = serde_json::to_value(record).ok()?;
    Envelope::new(kind, id, name, value).ok()
}

pub(super) fn encode_message(envelope: &Envelope) -> Result<Message, WireFailure> {
    let bytes = encode_socket(envelope)?;
    let text = String::from_utf8(bytes).map_err(|_| WireFailure::InvalidEnvelope)?;
    Ok(Message::Text(text.into()))
}
