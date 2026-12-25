use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) const EVENT_AGENT_START_FAILED: &str = "agent_start_failed";
pub(crate) const STEP_SPAWN: &str = "spawn";
pub(crate) const STEP_CONNECT: &str = "connect";
pub(crate) const STEP_INITIALIZE: &str = "initialize";
pub(crate) const STEP_SESSION_NEW: &str = "session/new";
pub(crate) const STEP_SETUP: &str = "setup";
pub(crate) const STEP_READY_CHECK: &str = "ready_check";

const UNKNOWN_EXIT_CODE: &str = "unknown";
const START_FAILED_LOG_MESSAGE: &str = "agent start failed";

pub(crate) struct StartFailureLogGate {
    enabled: AtomicBool,
}

impl StartFailureLogGate {
    pub(crate) fn new() -> Self {
        Self {
            enabled: AtomicBool::new(true),
        }
    }

    pub(crate) fn disable(&self) {
        self.enabled.store(false, Ordering::Release);
    }

    pub(crate) fn log_once(&self, agent: &str, step: &str, exit_code: Option<i32>) {
        if self.enabled.swap(false, Ordering::AcqRel) {
            log_agent_start_failed(agent, step, exit_code);
        }
    }
}

pub(crate) fn log_agent_start_failed(agent: &str, step: &str, exit_code: Option<i32>) {
    match exit_code {
        Some(code) => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = EVENT_AGENT_START_FAILED,
                agent = agent,
                step = step,
                exit_code = code,
                message = START_FAILED_LOG_MESSAGE
            );
        }
        None => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = EVENT_AGENT_START_FAILED,
                agent = agent,
                step = step,
                exit_code = UNKNOWN_EXIT_CODE,
                message = START_FAILED_LOG_MESSAGE
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::MakeWriter;

    use super::{
        EVENT_AGENT_START_FAILED, STEP_INITIALIZE, STEP_SPAWN, StartFailureLogGate,
        log_agent_start_failed,
    };

    #[derive(Clone)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl<'a> MakeWriter<'a> for LogBuffer {
        type Writer = LogBuffer;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            match self.0.lock() {
                Ok(mut buffer) => buffer.extend_from_slice(bytes),
                Err(poisoned) => poisoned.into_inner().extend_from_slice(bytes),
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture_warn_logs(f: impl FnOnce()) -> String {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .with_writer(LogBuffer(Arc::clone(&buffer)))
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = match buffer.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn logs_metadata_only_json_with_numeric_and_unknown_exit_codes() {
        let numeric = capture_warn_logs(|| {
            log_agent_start_failed("agent-a", STEP_INITIALIZE, Some(42));
        });
        assert_eq!(numeric.lines().count(), 1);
        assert!(numeric.contains("\"level\":\"WARN\""));
        assert!(numeric.contains(&format!("\"event\":\"{EVENT_AGENT_START_FAILED}\"")));
        assert!(numeric.contains("\"agent\":\"agent-a\""));
        assert!(numeric.contains(&format!("\"step\":\"{STEP_INITIALIZE}\"")));
        assert!(numeric.contains("\"exit_code\":42"));
        assert!(numeric.contains("\"message\":\"agent start failed\""));
        assert!(!numeric.contains("\"excerpt\""));

        let unknown = capture_warn_logs(|| {
            log_agent_start_failed("agent-b", STEP_SPAWN, None);
        });
        assert_eq!(unknown.lines().count(), 1);
        assert!(unknown.contains("\"exit_code\":\"unknown\""));
        assert!(!unknown.contains("\"excerpt\""));
    }

    #[test]
    fn gate_logs_once_and_stays_silent_after_disable() {
        let gate = StartFailureLogGate::new();
        let logs = capture_warn_logs(|| {
            gate.log_once("agent-a", STEP_SPAWN, Some(1));
            gate.log_once("agent-a", STEP_INITIALIZE, Some(2));
        });
        assert_eq!(logs.lines().count(), 1);
        assert!(logs.contains("\"exit_code\":1"));

        let disabled_gate = StartFailureLogGate::new();
        disabled_gate.disable();
        let disabled_logs = capture_warn_logs(|| {
            disabled_gate.log_once("agent-a", STEP_SPAWN, Some(3));
        });
        assert!(disabled_logs.is_empty());
    }
}
