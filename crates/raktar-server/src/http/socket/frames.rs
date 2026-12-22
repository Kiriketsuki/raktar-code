//! Socket frame constants and raktar-wire envelope helpers.

use axum::extract::ws::Message;
use raktar_wire::{Envelope, EnvelopeKind, ErrorPayload, WireFailure, encode_socket};
use serde::Serialize;

pub(super) const CATALOG_STREAM: &str = "catalog";
pub(super) const THREAD_STREAM: &str = "thread";
/// Frame requests that one socket writer has in flight with its stream task.
pub(super) const FRAME_REQUEST_CAPACITY: usize = 1;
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
