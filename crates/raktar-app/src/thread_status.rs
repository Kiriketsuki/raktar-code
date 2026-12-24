//! One thread status value for spec 13 B1 to B18.

pub const STATUS_QUEUED: &str = "queued";
pub const STATUS_PREPARING: &str = "preparing";
pub const STATUS_STARTING: &str = "starting";
pub const STATUS_RUNNING: &str = "running";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_INTERRUPTED: &str = "interrupted";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";
pub const STATUS_PENDING: &str = "pending";
pub const STATUS_WAITING: &str = "waiting";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThreadStatus {
    Idle,
    Queued,
    Preparing,
    Starting,
    Running,
    Completed,
    Interrupted,
    Failed,
    Cancelled,
}

impl ThreadStatus {
    /// Parse one run status of spec 13 B5. Unknown values of a newer server give none.
    pub fn from_run_status(status: &str) -> Option<Self> {
        match status {
            STATUS_QUEUED => Some(Self::Queued),
            STATUS_PREPARING => Some(Self::Preparing),
            STATUS_STARTING => Some(Self::Starting),
            STATUS_RUNNING => Some(Self::Running),
            STATUS_COMPLETED => Some(Self::Completed),
            STATUS_INTERRUPTED => Some(Self::Interrupted),
            STATUS_FAILED => Some(Self::Failed),
            STATUS_CANCELLED => Some(Self::Cancelled),
            _ => None,
        }
    }

    /// Status of the server chosen presented run. No presented run gives idle.
    pub fn from_presented_run(status: Option<&str>) -> Option<Self> {
        match status {
            None => Some(Self::Idle),
            Some(text) => Self::from_run_status(text),
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Preparing | Self::Starting | Self::Running
        )
    }
}

/// True when the run status is one of the active values of spec 13 B19.
pub fn is_active_status(status: &str) -> bool {
    ThreadStatus::from_run_status(status).is_some_and(ThreadStatus::is_active)
}

/// True when a run started for spec 13 B47. A queued run did not start yet.
/// A cancelled run without a start time never started, so it changes nothing.
pub fn run_has_started(status: &str, started_at: Option<&str>) -> bool {
    match status {
        STATUS_QUEUED => false,
        STATUS_CANCELLED => started_at.is_some(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a1_a2_each_status_value_parses_and_marks_its_activity() {
        let cases = [
            (STATUS_QUEUED, ThreadStatus::Queued, true),
            (STATUS_PREPARING, ThreadStatus::Preparing, true),
            (STATUS_STARTING, ThreadStatus::Starting, true),
            (STATUS_RUNNING, ThreadStatus::Running, true),
            (STATUS_COMPLETED, ThreadStatus::Completed, false),
            (STATUS_INTERRUPTED, ThreadStatus::Interrupted, false),
            (STATUS_FAILED, ThreadStatus::Failed, false),
            (STATUS_CANCELLED, ThreadStatus::Cancelled, false),
        ];
        for (text, expected, active) in cases {
            assert_eq!(ThreadStatus::from_run_status(text), Some(expected));
            assert_eq!(expected.is_active(), active);
            assert_eq!(is_active_status(text), active);
        }
    }

    #[test]
    fn a1_b1_no_presented_run_is_idle_and_unknown_status_gives_none() {
        assert_eq!(
            ThreadStatus::from_presented_run(None),
            Some(ThreadStatus::Idle)
        );
        assert!(!ThreadStatus::Idle.is_active());
        assert_eq!(
            ThreadStatus::from_presented_run(Some(STATUS_RUNNING)),
            Some(ThreadStatus::Running)
        );
        assert_eq!(ThreadStatus::from_presented_run(Some("waiting")), None);
        assert!(!is_active_status("waiting"));
        assert!(!is_active_status(""));
    }

    #[test]
    fn b47_run_has_started_skips_queued_and_cancelled_without_start() {
        let cases = [
            (STATUS_QUEUED, None, false),
            (STATUS_QUEUED, Some("t"), false),
            (STATUS_CANCELLED, None, false),
            (STATUS_CANCELLED, Some("t"), true),
            (STATUS_PREPARING, None, true),
            (STATUS_STARTING, None, true),
            (STATUS_RUNNING, Some("t"), true),
            (STATUS_COMPLETED, Some("t"), true),
            (STATUS_INTERRUPTED, Some("t"), true),
            (STATUS_FAILED, None, true),
        ];
        for (status, started_at, expected) in cases {
            assert_eq!(run_has_started(status, started_at), expected, "{status}");
        }
    }
}
