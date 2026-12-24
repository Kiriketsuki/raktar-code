use tracing_subscriber::fmt;

pub const COMPONENT: &str = "server";
const PANIC_EVENT: &str = "server_panic";
const PANIC_MESSAGE: &str = "server panicked";
const QUOTE_CHARS: [char; 3] = ['"', '\'', '`'];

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

/// Install a server panic hook that writes one safe log line and hides the standard panic text.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| log_panic(info)));
    }));
}

fn log_panic(info: &std::panic::PanicHookInfo<'_>) {
    let payload = info.payload();
    let raw = if let Some(value) = payload.downcast_ref::<&str>() {
        (*value).to_string()
    } else if let Some(value) = payload.downcast_ref::<String>() {
        value.clone()
    } else {
        String::from("unknown panic")
    };
    let location = match info.location() {
        Some(location) => format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        ),
        None => String::from("unknown"),
    };
    let text = single_line(panic_text_prefix(&raw));
    tracing::error!(
        component = COMPONENT,
        event = PANIC_EVENT,
        location = location.as_str(),
        text = text.as_str(),
        message = PANIC_MESSAGE
    );
}

pub(crate) fn panic_text_prefix(text: &str) -> &str {
    let Some(index) = text.find(|ch| QUOTE_CHARS.contains(&ch)) else {
        return text;
    };
    text.get(..index).unwrap_or_default()
}

pub(crate) fn single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::{panic_text_prefix, single_line};

    #[test]
    fn b56_500_server_panic_text_stops_at_first_quote() {
        assert_eq!(panic_text_prefix("bad \"private\" tail"), "bad ");
        assert_eq!(panic_text_prefix("bad 'private' tail"), "bad ");
        assert_eq!(panic_text_prefix("bad `private` tail"), "bad ");
        assert_eq!(panic_text_prefix("plain failure"), "plain failure");
        let text = single_line(panic_text_prefix("oops \"secret\""));
        assert!(text.contains("oops"));
        assert!(!text.contains("secret"));
    }
}
