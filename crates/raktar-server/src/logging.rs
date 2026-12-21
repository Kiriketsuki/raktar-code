use tracing_subscriber::fmt;

pub const COMPONENT: &str = "server";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoggingError;

pub fn init() -> Result<(), LoggingError> {
    fmt()
        .json()
        .flatten_event(true)
        .with_current_span(false)
        .with_span_list(false)
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|_| LoggingError)
}

pub fn info_event(identity: &str, event: &'static str, message: &str) {
    tracing::info!(
        component = COMPONENT,
        event = event,
        environment_identity = identity,
        message = message
    );
}

pub fn warn_event(identity: &str, event: &'static str, message: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = event,
        environment_identity = identity,
        message = message
    );
}

pub fn error_event(identity: &str, event: &'static str, tag: &'static str, message: &str) {
    tracing::error!(
        component = COMPONENT,
        event = event,
        environment_identity = identity,
        error_tag = tag,
        message = message
    );
}
