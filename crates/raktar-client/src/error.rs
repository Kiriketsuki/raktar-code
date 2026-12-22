//! Error values returned by the client boundary.

use std::fmt;

use raktar_wire::{ErrorPayload, ErrorTag, WireFailure};

/// Category of a client failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientErrorKind {
    Transport,
    Protocol,
    Server(Box<ErrorPayload>),
    Input,
    Runtime,
}

/// Error value with safe text and no stored secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    kind: ClientErrorKind,
    message: &'static str,
}

impl ClientError {
    pub fn kind(&self) -> &ClientErrorKind {
        &self.kind
    }

    pub fn message(&self) -> &str {
        match &self.kind {
            ClientErrorKind::Server(payload) => payload.message.as_str(),
            _ => self.message,
        }
    }

    /// A blocking failure stops the backoff and moves the connection to Failed.
    pub fn is_blocking(&self) -> bool {
        match &self.kind {
            ClientErrorKind::Transport => false,
            ClientErrorKind::Server(payload) => {
                !matches!(payload.tag, ErrorTag::Unavailable | ErrorTag::InternalError)
            }
            ClientErrorKind::Protocol | ClientErrorKind::Input | ClientErrorKind::Runtime => true,
        }
    }

    pub fn transport(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Transport, message)
    }

    pub fn protocol(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Protocol, message)
    }

    pub fn input(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Input, message)
    }

    pub fn runtime(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Runtime, message)
    }

    pub fn server(payload: ErrorPayload) -> Self {
        Self {
            kind: ClientErrorKind::Server(Box::new(payload)),
            message: "",
        }
    }

    fn new(kind: ClientErrorKind, message: &'static str) -> Self {
        Self { kind, message }
    }
}

impl From<WireFailure> for ClientError {
    fn from(failure: WireFailure) -> Self {
        Self::protocol(failure.message())
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for ClientError {}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_wire::ErrorTag;

    fn server_error(tag: ErrorTag) -> ClientError {
        ClientError::server(ErrorPayload::new(tag, "server error"))
    }

    #[test]
    fn failure_classes_follow_spec_14_b45_to_b57() {
        assert!(!ClientError::transport("network failure").is_blocking());
        assert!(!ClientError::transport("time limit").is_blocking());
        assert!(!ClientError::transport("connection break").is_blocking());
        assert!(!server_error(ErrorTag::Unavailable).is_blocking());
        assert!(!server_error(ErrorTag::InternalError).is_blocking());
        assert!(server_error(ErrorTag::Unauthenticated).is_blocking());
        assert!(server_error(ErrorTag::ScopeDenied).is_blocking());
        assert!(server_error(ErrorTag::VersionUnsupported).is_blocking());
        assert!(ClientError::protocol("protocol").is_blocking());
        assert!(ClientError::input("input").is_blocking());
        assert!(ClientError::runtime("runtime").is_blocking());
    }

    #[test]
    fn failure_class_uses_the_error_tag_not_the_retryable_flag() {
        let unavailable: ErrorPayload = serde_json::from_str(
            r#"{"tag":"unavailable","message":"not ready","retryable":false}"#,
        )
        .expect("unavailable payload");
        assert!(!ClientError::server(unavailable).is_blocking());
        let rejected: ErrorPayload = serde_json::from_str(
            r#"{"tag":"unauthenticated","message":"bad token","retryable":true}"#,
        )
        .expect("rejected payload");
        assert!(ClientError::server(rejected).is_blocking());
    }
}
