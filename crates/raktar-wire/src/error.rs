//! Error tags, error payloads and frame failure values.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const HTTP_BAD_REQUEST: u16 = 400;
const HTTP_UNAUTHORIZED: u16 = 401;
const HTTP_FORBIDDEN: u16 = 403;
const HTTP_NOT_FOUND: u16 = 404;
const HTTP_CONFLICT: u16 = 409;
const HTTP_PAYLOAD_TOO_LARGE: u16 = 413;
const HTTP_UPGRADE_REQUIRED: u16 = 426;
const HTTP_INTERNAL_SERVER_ERROR: u16 = 500;
const HTTP_SERVICE_UNAVAILABLE: u16 = 503;

/// Stable kebab-case error tag of the wire protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorTag {
    Unauthenticated,
    ScopeDenied,
    InvalidRequest,
    NotFound,
    Conflict,
    PayloadTooLarge,
    VersionUnsupported,
    Unavailable,
    InternalError,
}

impl ErrorTag {
    /// Kebab-case wire name of the tag.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::ScopeDenied => "scope-denied",
            Self::InvalidRequest => "invalid-request",
            Self::NotFound => "not-found",
            Self::Conflict => "conflict",
            Self::PayloadTooLarge => "payload-too-large",
            Self::VersionUnsupported => "version-unsupported",
            Self::Unavailable => "unavailable",
            Self::InternalError => "internal-error",
        }
    }

    /// HTTP status for the tag. A socket uses the tag only.
    pub const fn http_status(self) -> u16 {
        match self {
            Self::Unauthenticated => HTTP_UNAUTHORIZED,
            Self::ScopeDenied => HTTP_FORBIDDEN,
            Self::InvalidRequest => HTTP_BAD_REQUEST,
            Self::NotFound => HTTP_NOT_FOUND,
            Self::Conflict => HTTP_CONFLICT,
            Self::PayloadTooLarge => HTTP_PAYLOAD_TOO_LARGE,
            Self::VersionUnsupported => HTTP_UPGRADE_REQUIRED,
            Self::Unavailable => HTTP_SERVICE_UNAVAILABLE,
            Self::InternalError => HTTP_INTERNAL_SERVER_ERROR,
        }
    }

    /// Whether a client may retry the same request later.
    pub const fn retryable(self) -> bool {
        matches!(self, Self::Unavailable | Self::InternalError)
    }
}

/// Error body of an error reply or socket error frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub tag: ErrorTag,
    pub message: String,
    retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Map<String, Value>>,
}

impl ErrorPayload {
    /// Build a safe error payload with the retryable flag of the tag.
    pub fn new(tag: ErrorTag, message: impl Into<String>) -> Self {
        Self {
            tag,
            message: message.into(),
            retryable: tag.retryable(),
            details: None,
        }
    }

    /// Return a copy with safe detail fields.
    pub fn with_details(self, details: Map<String, Value>) -> Self {
        Self {
            details: Some(details),
            ..self
        }
    }

    /// Whether a client may retry the same request later.
    pub const fn retryable(&self) -> bool {
        self.retryable
    }
}

/// Boundary failure while decoding or encoding one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireFailure {
    TooLarge,
    MalformedJson,
    InvalidEnvelope,
    VersionUnsupported,
}

impl WireFailure {
    /// Error tag that the server sends or closes the socket with.
    pub const fn tag(self) -> ErrorTag {
        match self {
            Self::TooLarge => ErrorTag::PayloadTooLarge,
            Self::MalformedJson | Self::InvalidEnvelope => ErrorTag::InvalidRequest,
            Self::VersionUnsupported => ErrorTag::VersionUnsupported,
        }
    }

    /// HTTP status for the failure.
    pub const fn http_status(self) -> u16 {
        self.tag().http_status()
    }

    /// Safe message with no secret, path or prompt.
    pub const fn message(self) -> &'static str {
        match self {
            Self::TooLarge => "payload exceeds the size limit",
            Self::MalformedJson => "frame is not valid JSON",
            Self::InvalidEnvelope => "envelope is not valid",
            Self::VersionUnsupported => "wire version is not supported",
        }
    }

    /// Error payload for an error reply or error frame.
    pub fn error_payload(self) -> ErrorPayload {
        ErrorPayload::new(self.tag(), self.message())
    }
}
