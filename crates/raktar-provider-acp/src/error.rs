//! Stable driver error values and their tags.

use std::fmt;

use agent_client_protocol::{
    Error as SdkError, ErrorCode, is_connection_terminated, is_incoming_transport_closed,
};

/// A driver failure with a stable tag and safe message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpError {
    InitializeTimeout,
    SessionNewTimeout,
    SessionLoadTimeout,
    SessionResumeTimeout,
    DeleteTimeout,
    StopTimeout,
    SignInRequired { methods: Vec<String> },
    ReactivationUnsupported,
    RejectedRequest,
    MalformedFrame,
    TransportClosed,
    ModelNotAdvertised { model: String },
    TurnAlreadyActive,
    NoActiveTurn,
    InvalidFolder,
    InvalidSessionId,
    NotInitialized,
    ProtocolError,
    Internal,
}

impl AcpError {
    /// Stable kebab-case tag of the error value.
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::InitializeTimeout => "initialize-timeout",
            Self::SessionNewTimeout => "session-new-timeout",
            Self::SessionLoadTimeout => "session-load-timeout",
            Self::SessionResumeTimeout => "session-resume-timeout",
            Self::DeleteTimeout => "delete-timeout",
            Self::StopTimeout => "stop-timeout",
            Self::SignInRequired { .. } => "sign-in-required",
            Self::ReactivationUnsupported => "reactivation-unsupported",
            Self::RejectedRequest => "request-rejected",
            Self::MalformedFrame => "malformed-frame",
            Self::TransportClosed => "transport-closed",
            Self::ModelNotAdvertised { .. } => "model-not-advertised",
            Self::TurnAlreadyActive => "turn-already-active",
            Self::NoActiveTurn => "no-active-turn",
            Self::InvalidFolder => "invalid-folder",
            Self::InvalidSessionId => "invalid-session-id",
            Self::NotInitialized => "not-initialized",
            Self::ProtocolError => "protocol-error",
            Self::Internal => "internal-error",
        }
    }

    /// Safe message with no secret, path or prompt text.
    pub fn message(&self) -> String {
        match self {
            Self::ModelNotAdvertised { model } => {
                format!("The agent does not offer model {model}. Choose another model.")
            }
            _ => self.static_message().to_owned(),
        }
    }

    const fn static_message(&self) -> &'static str {
        match self {
            Self::InitializeTimeout => "agent did not answer initialize in time",
            Self::SessionNewTimeout => "agent did not answer session new in time",
            Self::SessionLoadTimeout => "agent did not answer session load in time",
            Self::SessionResumeTimeout => "agent did not answer session resume in time",
            Self::DeleteTimeout => "agent did not answer session delete in time",
            Self::StopTimeout => "agent did not confirm the stop in time",
            Self::SignInRequired { .. } => "agent requires sign-in",
            Self::ReactivationUnsupported => {
                "agent supports neither session load nor session resume"
            }
            Self::RejectedRequest => "agent rejected the request",
            Self::MalformedFrame => "agent sent a malformed frame",
            Self::TransportClosed => "agent connection closed",
            Self::ModelNotAdvertised { .. } => "model is not in the agent model list",
            Self::TurnAlreadyActive => "a turn is already active",
            Self::NoActiveTurn => "no turn is active",
            Self::InvalidFolder => "folder must be an absolute path",
            Self::InvalidSessionId => "session id must not be empty",
            Self::NotInitialized => "connection is not initialized",
            Self::ProtocolError => "agent rejected the request",
            Self::Internal => "internal driver error",
        }
    }

    /// Advertised sign-in method names for a sign-in error.
    pub fn sign_in_methods(&self) -> &[String] {
        match self {
            Self::SignInRequired { methods } => methods,
            _ => &[],
        }
    }
}

impl fmt::Display for AcpError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message())
    }
}

impl std::error::Error for AcpError {}

pub(crate) fn from_protocol_error(error: &SdkError, auth_methods: &[String]) -> AcpError {
    if is_incoming_transport_closed(error) || is_connection_terminated(error) {
        return AcpError::TransportClosed;
    }
    if error.code == ErrorCode::AUTH_REQUIRED {
        return AcpError::SignInRequired {
            methods: auth_methods.to_vec(),
        };
    }
    if error.code == ErrorCode::PARSE_ERROR {
        return AcpError::MalformedFrame;
    }
    if (error.code == ErrorCode::INVALID_REQUEST || error.code == ErrorCode::INVALID_PARAMS)
        && !is_local_protocol_error(error)
    {
        return AcpError::RejectedRequest;
    }
    if error.code == ErrorCode::INVALID_REQUEST || error.code == ErrorCode::INVALID_PARAMS {
        return AcpError::MalformedFrame;
    }
    AcpError::ProtocolError
}

fn is_local_protocol_error(error: &SdkError) -> bool {
    // The SDK reports a malformed initialize reply as invalid params.
    // This depends on the agent-client-protocol 5.9.0 error text.
    // The malformed_response_frame_reports_malformed_frame test catches a change.
    error.data.as_ref().is_some_and(|data| {
        data.as_str()
            .is_some_and(|text| text.contains("protocolVersion"))
    })
}
