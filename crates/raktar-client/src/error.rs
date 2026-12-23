//! Error values returned by the client boundary.

use std::fmt;

use raktar_wire::{ErrorPayload, ErrorReason, ErrorTag, Scope, WireFailure};

use crate::failure::FailureReason;

/// Category of a client failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientErrorKind {
    Transport,
    Protocol,
    Server(Box<ErrorPayload>),
    Input,
    Runtime,
}

/// Typed values of one server refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRefusal {
    pub tag: ErrorTag,
    pub reason: Option<ErrorReason>,
    pub required_scope: Option<Scope>,
}

/// Error value with safe text and no stored secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    kind: ClientErrorKind,
    message: &'static str,
    reason: Option<FailureReason>,
}

impl ClientError {
    pub fn kind(&self) -> &ClientErrorKind {
        &self.kind
    }

    /// Typed reason of the spec 14 failure table when the cause names one.
    pub fn reason(&self) -> Option<FailureReason> {
        self.reason
    }

    /// Stable tag of the error kind for logs and records.
    pub fn tag(&self) -> &'static str {
        match &self.kind {
            ClientErrorKind::Transport => "transport",
            ClientErrorKind::Protocol => "protocol",
            ClientErrorKind::Server(payload) => payload.tag.as_str(),
            ClientErrorKind::Input => "input",
            ClientErrorKind::Runtime => "runtime",
        }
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

    /// Typed tag, reason and required scope of a server refusal.
    pub fn refusal(&self) -> Option<CommandRefusal> {
        match &self.kind {
            ClientErrorKind::Server(payload) => Some(CommandRefusal {
                tag: payload.tag,
                reason: payload.reason(),
                required_scope: payload.required_scope(),
            }),
            ClientErrorKind::Transport
            | ClientErrorKind::Protocol
            | ClientErrorKind::Input
            | ClientErrorKind::Runtime => None,
        }
    }

    pub fn transport(reason: FailureReason, message: &'static str) -> Self {
        Self::new(ClientErrorKind::Transport, Some(reason), message)
    }

    pub fn protocol(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Protocol, None, message)
    }

    pub fn protocol_with(reason: FailureReason, message: &'static str) -> Self {
        Self::new(ClientErrorKind::Protocol, Some(reason), message)
    }

    pub fn input(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Input, None, message)
    }

    pub fn input_with(reason: FailureReason, message: &'static str) -> Self {
        Self::new(ClientErrorKind::Input, Some(reason), message)
    }

    pub fn runtime(message: &'static str) -> Self {
        Self::new(ClientErrorKind::Runtime, None, message)
    }

    pub fn server(payload: ErrorPayload) -> Self {
        let reason = FailureReason::from_server_tag(payload.tag);
        Self {
            kind: ClientErrorKind::Server(Box::new(payload)),
            message: "",
            reason,
        }
    }

    fn new(kind: ClientErrorKind, reason: Option<FailureReason>, message: &'static str) -> Self {
        Self {
            kind,
            message,
            reason,
        }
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
    use serde_json::{Map, Value, json};

    fn server_error(tag: ErrorTag) -> ClientError {
        ClientError::server(ErrorPayload::new(tag, "server error"))
    }

    fn refusal_error(tag: ErrorTag, details: Map<String, Value>) -> ClientError {
        ClientError::server(ErrorPayload::new(tag, "refused").with_details(details))
    }

    #[test]
    fn failure_classes_follow_spec_14_b45_to_b57() {
        assert!(
            !ClientError::transport(FailureReason::NetworkFailure, "network failure").is_blocking()
        );
        assert!(!ClientError::transport(FailureReason::TimeLimit, "time limit").is_blocking());
        assert!(
            !ClientError::transport(FailureReason::ConnectionBreak, "connection break")
                .is_blocking()
        );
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
    fn a21_client_errors_report_typed_reasons() {
        let time_limit = ClientError::transport(FailureReason::TimeLimit, "time limit");
        assert_eq!(time_limit.reason(), Some(FailureReason::TimeLimit));
        let mismatch =
            ClientError::protocol_with(FailureReason::EnvironmentMismatch, "environment mismatch");
        assert_eq!(mismatch.reason(), Some(FailureReason::EnvironmentMismatch));
        let credential = ClientError::input_with(FailureReason::NoCredential, "no credential");
        assert_eq!(credential.reason(), Some(FailureReason::NoCredential));
        let rejected = server_error(ErrorTag::Unauthenticated);
        assert_eq!(rejected.reason(), Some(FailureReason::RejectedCredential));
        assert_eq!(ClientError::protocol("protocol").reason(), None);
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

    #[test]
    fn refusal_values_distinguish_domain_cases_and_missing_scope() {
        let conflict = server_error(ErrorTag::Conflict)
            .refusal()
            .expect("conflict refusal");
        assert_eq!(conflict.tag, ErrorTag::Conflict);
        assert_eq!(conflict.reason, None);

        let mut unknown_project = Map::new();
        unknown_project.insert("reason".into(), json!("unknown-project"));
        let unknown_project = refusal_error(ErrorTag::NotFound, unknown_project)
            .refusal()
            .expect("unknown project refusal");
        assert_eq!(unknown_project.tag, ErrorTag::NotFound);
        assert_eq!(unknown_project.reason, Some(ErrorReason::UnknownProject));

        let mut unknown_thread = Map::new();
        unknown_thread.insert("reason".into(), json!("unknown-thread"));
        let unknown_thread = refusal_error(ErrorTag::NotFound, unknown_thread)
            .refusal()
            .expect("unknown thread refusal");
        assert_eq!(unknown_thread.tag, ErrorTag::NotFound);
        assert_eq!(unknown_thread.reason, Some(ErrorReason::UnknownThread));
        assert_ne!(unknown_project.reason, unknown_thread.reason);

        let mut disabled = Map::new();
        disabled.insert("reason".into(), json!("provider-disabled"));
        let disabled = refusal_error(ErrorTag::Conflict, disabled)
            .refusal()
            .expect("disabled provider refusal");
        assert_eq!(disabled.tag, ErrorTag::Conflict);
        assert_eq!(disabled.reason, Some(ErrorReason::ProviderDisabled));

        let mut text_limit = Map::new();
        text_limit.insert("reason".into(), json!("invalid-request"));
        let text_limit = refusal_error(ErrorTag::InvalidRequest, text_limit)
            .refusal()
            .expect("text limit refusal");
        assert_eq!(text_limit.tag, ErrorTag::InvalidRequest);
        assert_eq!(text_limit.reason, Some(ErrorReason::InvalidRequest));

        let mut scope = Map::new();
        scope.insert("required_scope".into(), json!("state-operate"));
        let scope = refusal_error(ErrorTag::ScopeDenied, scope)
            .refusal()
            .expect("scope refusal");
        assert_eq!(scope.tag, ErrorTag::ScopeDenied);
        assert_eq!(scope.required_scope, Some(Scope::StateOperate));
        assert_eq!(scope.reason, None);
    }
}
