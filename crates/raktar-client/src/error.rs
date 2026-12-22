//! Error values returned by the client boundary.

use std::fmt;

use raktar_wire::{ErrorPayload, WireFailure};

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
            ClientErrorKind::Server(payload) => !payload.retryable(),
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
