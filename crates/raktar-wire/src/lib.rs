#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )
)]

//! Wire contract for Raktar Code clients and server.
//!
//! This crate holds the envelope, frame limits, version rule, error tags and
//! the session, pass and stream records of the wire protocol.
//! It defines no domain event type.

mod envelope;
mod error;
mod frame;
mod limits;
mod secrets;
mod session;
mod stream;
mod timestamp;

pub use envelope::{Envelope, EnvelopeKind, VERSION_PATH_PREFIX, WIRE_VERSION};
pub use error::{ErrorPayload, ErrorTag, WireFailure};
pub use frame::{
    FrameKind, decode_frame, decode_http, decode_socket, encode_frame, encode_http, encode_socket,
};
pub use limits::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, MAX_HTTP_BODY_BYTES,
    MAX_SOCKET_FRAME_BYTES, THREAD_REPLAY_MAX_BYTES, THREAD_REPLAY_MAX_EVENTS,
};
pub use secrets::{ConnectionPass, SessionToken, StartupToken};
pub use session::{PassReply, SessionStartReply, SessionStartRequest};
pub use stream::{
    CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate, HistoryPageReply, TextChunk,
    TextChunkTargetKind, ThreadSnapshot, ThreadUpdate,
};
pub use timestamp::{Timestamp, TimestampError};
