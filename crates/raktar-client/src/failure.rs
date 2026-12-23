//! Typed failure reasons of the spec 14 failure table.

use raktar_wire::ErrorTag;

/// Reason shown for a connection failure. Spec 14 failure table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailureReason {
    NetworkFailure,
    TimeLimit,
    ConnectionBreak,
    NoAnswer,
    ServerError,
    ConnectionLimit,
    NoCredential,
    ExpiredSession,
    RevokedSession,
    RejectedCredential,
    ClockDifference,
    MissingScope,
    EnvironmentMismatch,
    VersionsDoNotFit,
}

impl FailureReason {
    /// Stable kebab-case name of the reason.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::NetworkFailure => "network-failure",
            Self::TimeLimit => "time-limit",
            Self::ConnectionBreak => "connection-break",
            Self::NoAnswer => "no-answer",
            Self::ServerError => "server-error",
            Self::ConnectionLimit => "connection-limit",
            Self::NoCredential => "no-credential",
            Self::ExpiredSession => "expired-session",
            Self::RevokedSession => "revoked-session",
            Self::RejectedCredential => "rejected-credential",
            Self::ClockDifference => "clock-difference",
            Self::MissingScope => "missing-scope",
            Self::EnvironmentMismatch => "environment-mismatch",
            Self::VersionsDoNotFit => "versions-do-not-fit",
        }
    }

    /// Whether the reason stops backoff and moves the connection to Failed.
    pub const fn is_blocking(self) -> bool {
        matches!(
            self,
            Self::NoCredential
                | Self::ExpiredSession
                | Self::RevokedSession
                | Self::RejectedCredential
                | Self::ClockDifference
                | Self::MissingScope
                | Self::EnvironmentMismatch
                | Self::VersionsDoNotFit
        )
    }

    /// Reason that a server error tag maps to when the table names one.
    pub const fn from_server_tag(tag: ErrorTag) -> Option<Self> {
        match tag {
            ErrorTag::Unavailable | ErrorTag::InternalError => Some(Self::ServerError),
            ErrorTag::Unauthenticated => Some(Self::RejectedCredential),
            ErrorTag::ScopeDenied => Some(Self::MissingScope),
            ErrorTag::VersionUnsupported => Some(Self::VersionsDoNotFit),
            ErrorTag::InvalidRequest
            | ErrorTag::NotFound
            | ErrorTag::Conflict
            | ErrorTag::PayloadTooLarge => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a21_failure_reason_table_has_each_reason_and_class() {
        let temporary = [
            (FailureReason::NetworkFailure, "network-failure"),
            (FailureReason::TimeLimit, "time-limit"),
            (FailureReason::ConnectionBreak, "connection-break"),
            (FailureReason::NoAnswer, "no-answer"),
            (FailureReason::ServerError, "server-error"),
            (FailureReason::ConnectionLimit, "connection-limit"),
        ];
        for (reason, tag) in temporary {
            assert_eq!(reason.tag(), tag);
            assert!(!reason.is_blocking());
        }
        let blocking = [
            (FailureReason::NoCredential, "no-credential"),
            (FailureReason::ExpiredSession, "expired-session"),
            (FailureReason::RevokedSession, "revoked-session"),
            (FailureReason::RejectedCredential, "rejected-credential"),
            (FailureReason::ClockDifference, "clock-difference"),
            (FailureReason::MissingScope, "missing-scope"),
            (FailureReason::EnvironmentMismatch, "environment-mismatch"),
            (FailureReason::VersionsDoNotFit, "versions-do-not-fit"),
        ];
        for (reason, tag) in blocking {
            assert_eq!(reason.tag(), tag);
            assert!(reason.is_blocking());
        }
    }

    #[test]
    fn a21_server_tags_map_to_typed_failure_reasons() {
        assert_eq!(
            FailureReason::from_server_tag(ErrorTag::Unavailable),
            Some(FailureReason::ServerError)
        );
        assert_eq!(
            FailureReason::from_server_tag(ErrorTag::InternalError),
            Some(FailureReason::ServerError)
        );
        assert_eq!(
            FailureReason::from_server_tag(ErrorTag::Unauthenticated),
            Some(FailureReason::RejectedCredential)
        );
        assert_eq!(
            FailureReason::from_server_tag(ErrorTag::ScopeDenied),
            Some(FailureReason::MissingScope)
        );
        assert_eq!(
            FailureReason::from_server_tag(ErrorTag::VersionUnsupported),
            Some(FailureReason::VersionsDoNotFit)
        );
        assert_eq!(FailureReason::from_server_tag(ErrorTag::NotFound), None);
    }
}
