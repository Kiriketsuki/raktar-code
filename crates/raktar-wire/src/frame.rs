//! Frame encoding and decoding with size and version checks.

use serde_json::Value;

use crate::envelope::{Envelope, WIRE_VERSION};
use crate::error::WireFailure;
use crate::limits::{MAX_HTTP_BODY_BYTES, MAX_SOCKET_FRAME_BYTES};

const REQUIRED_FIELDS: [&str; 5] = ["version", "kind", "id", "name", "payload"];

/// Transport frame with its own byte limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Http,
    Socket,
}

impl FrameKind {
    /// Maximum frame size in bytes.
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Http => MAX_HTTP_BODY_BYTES,
            Self::Socket => MAX_SOCKET_FRAME_BYTES,
        }
    }
}

/// Decode one frame and check its size limit, JSON shape and version.
pub fn decode_frame(bytes: &[u8], frame: FrameKind) -> Result<Envelope, WireFailure> {
    check_size(bytes.len(), frame)?;
    decode_envelope(bytes)
}

fn decode_envelope(bytes: &[u8]) -> Result<Envelope, WireFailure> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| WireFailure::MalformedJson)?;
    check_version_and_fields(&raw)?;
    let envelope: Envelope =
        serde_json::from_value(raw).map_err(|_| WireFailure::InvalidEnvelope)?;
    envelope.validate()?;
    Ok(envelope)
}

/// Encode one envelope as a frame and check its size limit and version.
pub fn encode_frame(envelope: &Envelope, frame: FrameKind) -> Result<Vec<u8>, WireFailure> {
    encode_envelope(envelope, Some(frame))
}

fn encode_envelope(
    envelope: &Envelope,
    frame: Option<FrameKind>,
) -> Result<Vec<u8>, WireFailure> {
    envelope.validate()?;
    let bytes = serde_json::to_vec(envelope).map_err(|_| WireFailure::InvalidEnvelope)?;
    if let Some(frame) = frame {
        check_size(bytes.len(), frame)?;
    }
    Ok(bytes)
}

/// Decode one HTTP body.
pub fn decode_http(body: &[u8]) -> Result<Envelope, WireFailure> {
    decode_frame(body, FrameKind::Http)
}

/// Decode one HTTP reply. Spec 02 B5 bounds a request only.
pub fn decode_http_reply(body: &[u8]) -> Result<Envelope, WireFailure> {
    decode_envelope(body)
}

/// Encode one HTTP body.
pub fn encode_http(envelope: &Envelope) -> Result<Vec<u8>, WireFailure> {
    encode_frame(envelope, FrameKind::Http)
}

/// Encode one HTTP reply. Spec 02 B5 bounds a request only.
pub fn encode_http_reply(envelope: &Envelope) -> Result<Vec<u8>, WireFailure> {
    encode_envelope(envelope, None)
}

/// Decode one WebSocket text frame.
pub fn decode_socket(frame: &[u8]) -> Result<Envelope, WireFailure> {
    decode_frame(frame, FrameKind::Socket)
}

/// Encode one WebSocket text frame.
pub fn encode_socket(envelope: &Envelope) -> Result<Vec<u8>, WireFailure> {
    encode_frame(envelope, FrameKind::Socket)
}

fn check_size(length: usize, frame: FrameKind) -> Result<(), WireFailure> {
    if length > frame.max_bytes() {
        return Err(WireFailure::TooLarge);
    }
    Ok(())
}

fn check_version_and_fields(raw: &Value) -> Result<(), WireFailure> {
    let object = raw.as_object().ok_or(WireFailure::InvalidEnvelope)?;
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or(WireFailure::InvalidEnvelope)?;
    if version != u64::from(WIRE_VERSION) {
        return Err(WireFailure::VersionUnsupported);
    }
    if REQUIRED_FIELDS
        .iter()
        .any(|field| !object.contains_key(*field))
    {
        return Err(WireFailure::InvalidEnvelope);
    }
    Ok(())
}
