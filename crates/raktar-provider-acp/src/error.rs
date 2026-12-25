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
    SessionCloseTimeout,
    StopTimeout,
    SignInRequired { methods: Vec<String> },
    ReactivationUnsupported,
    RejectedRequest,
    MalformedFrame,
    TransportClosed,
    ProtocolVersion2,
    ModelNotAdvertised { model: String },
    ModelRefused { model: String },
    TurnAlreadyActive,
    NoActiveTurn,
    RequestNotFound,
    InvalidFolder,
    InvalidSessionId,
    NotInitialized,
    ProtocolError,
    Internal,
}

/// Driver failure together with the raw agent error text, when one exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpErrorDetail {
    pub error: AcpError,
    pub agent_text: Option<String>,
}

impl AcpErrorDetail {
    pub fn without_text(error: AcpError) -> Self {
        Self {
            error,
            agent_text: None,
        }
    }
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
            Self::SessionCloseTimeout => "session-close-timeout",
            Self::StopTimeout => "stop-timeout",
            Self::SignInRequired { .. } => "sign-in-required",
            Self::ReactivationUnsupported => "reactivation-unsupported",
            Self::RejectedRequest => "request-rejected",
            Self::MalformedFrame => "malformed-frame",
            Self::TransportClosed => "transport-closed",
            Self::ProtocolVersion2 => "protocol-version-2",
            Self::ModelNotAdvertised { .. } | Self::ModelRefused { .. } => "model-not-advertised",
            Self::TurnAlreadyActive => "turn-already-active",
            Self::NoActiveTurn => "no-active-turn",
            Self::RequestNotFound => "request-not-found",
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
            Self::InitializeTimeout => "agent did not answer initialize in time".to_owned(),
            Self::SessionNewTimeout => "agent did not answer session new in time".to_owned(),
            Self::SessionLoadTimeout => "agent did not answer session load in time".to_owned(),
            Self::SessionResumeTimeout => "agent did not answer session resume in time".to_owned(),
            Self::DeleteTimeout => "agent did not answer session delete in time".to_owned(),
            Self::SessionCloseTimeout => "agent did not answer session close in time".to_owned(),
            Self::StopTimeout => "agent did not confirm the stop in time".to_owned(),
            Self::SignInRequired { .. } => "agent requires sign-in".to_owned(),
            Self::ReactivationUnsupported => {
                "agent supports neither session load nor session resume".to_owned()
            }
            Self::RejectedRequest => "agent rejected the request".to_owned(),
            Self::MalformedFrame => "agent sent a malformed frame".to_owned(),
            Self::TransportClosed => "agent connection closed".to_owned(),
            Self::ProtocolVersion2 => {
                "agent answered initialize in the protocol version 2 form".to_owned()
            }
            Self::ModelNotAdvertised { model } | Self::ModelRefused { model } => {
                Self::unstarted_thread_model_message(model)
            }
            Self::TurnAlreadyActive => "a turn is already active".to_owned(),
            Self::NoActiveTurn => "no turn is active".to_owned(),
            Self::RequestNotFound => "approval request is not pending".to_owned(),
            Self::InvalidFolder => "folder must be an absolute path".to_owned(),
            Self::InvalidSessionId => "session id must not be empty".to_owned(),
            Self::NotInitialized => "connection is not initialized".to_owned(),
            Self::ProtocolError => "agent rejected the request".to_owned(),
            Self::Internal => "internal driver error".to_owned(),
        }
    }

    /// Safe message for a model error in a thread with no turn yet (spec 05 E20).
    pub fn unstarted_thread_model_message(model: &str) -> String {
        format!("The agent does not offer model {model}. Choose another model.")
    }

    /// Safe message for a model error in a started thread (spec 05 E20).
    pub fn started_thread_model_message(model: &str) -> String {
        format!(
            "The agent does not offer model {model}. Start a new thread with another model, or set the agent that offers this model."
        )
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
