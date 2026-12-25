//! Texts of the tool rows, plan row, run rows, error row and notice row.

use std::time::Duration;

pub const KIND_COMMAND: &str = "Command";
pub const KIND_FILE_READ: &str = "File read";
pub const KIND_FILE_CHANGE: &str = "File change";
pub const KIND_SEARCH: &str = "Search";
pub const KIND_WEB_SEARCH: &str = "Web search";
pub const KIND_OTHER_TOOL: &str = "Tool";
pub const KIND_REASONING: &str = "Reasoning";
pub const KIND_ERROR: &str = "Error";
pub const KIND_NOTICE: &str = "Notice";
pub const KIND_PLAN: &str = "Plan";
pub const KIND_STATUS: &str = "Working";
pub const KIND_THINKING: &str = "Thinking";
pub const KIND_INTERRUPTED_RUN: &str = "Run stopped";

pub const ICON_COMMAND: &str = "$";
pub const ICON_FILE_READ: &str = "▤";
pub const ICON_FILE_CHANGE: &str = "✎";
pub const ICON_SEARCH: &str = "⌕";
pub const ICON_WEB_SEARCH: &str = "↗";
pub const ICON_OTHER_TOOL: &str = "◆";
pub const ICON_REASONING: &str = "◇";
pub const ICON_ERROR: &str = "!";
pub const ICON_WARNING: &str = "⚠";
pub const ICON_STATUS: &str = "•";
pub const ICON_THINKING: &str = "…";
pub const ICON_STOP: &str = "■";
pub const ICON_PLAN: &str = "☰";
pub const MARK_CLOSED: &str = "▸";
pub const MARK_OPEN: &str = "▾";

pub const STATE_RUNNING: &str = "Running";
pub const STATE_WAITING: &str = "Waiting";
pub const STATE_FAILED: &str = "Failed";
pub const STATE_STOPPED: &str = "Stopped";
pub const STATE_DECLINED: &str = "Declined";
pub const ROW_OPEN_STATE: &str = "Open";
pub const ROW_CLOSED_STATE: &str = "Closed";

pub const DETAIL_INPUT_LABEL: &str = "Input";
pub const DETAIL_OUTPUT_LABEL: &str = "Output";
pub const DETAIL_CHANGED_FILES_LABEL: &str = "Changed files";
pub const OPEN_DIFF_CONTROL_LABEL: &str = "Changes since last commit";
pub const CUT_MARKER: &str = "\n[cut]";

pub fn open_diff_aria_label(display_path: &str) -> String {
    format!("Open changes since last commit for {display_path}")
}

pub const THINKING_START: &str = "Starting the agent";
pub const THINKING_WORKING: &str = "The agent is working";

pub const fn disclosure_mark(open: bool) -> &'static str {
    if open { MARK_OPEN } else { MARK_CLOSED }
}

pub const STEP_PENDING_WORD: &str = "Pending";
pub const STEP_RUNNING_WORD: &str = "Running";
pub const STEP_COMPLETED_WORD: &str = "Completed";

pub const ERROR_GENERAL_LABEL: &str = "Agent error";
pub const STOPPED_BY_PERSON: &str = "Stopped by a person";
pub const STOPPED_GENERIC: &str = "The run was interrupted";
pub const WARNING_WORD: &str = "Warning";

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3_600;

pub fn status_label(elapsed: Duration) -> String {
    format!("Working for {}", duration_text(elapsed))
}

pub fn duration_text(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    if seconds < SECONDS_PER_MINUTE {
        format!("{seconds}s")
    } else if seconds < SECONDS_PER_HOUR {
        format!(
            "{}m {}s",
            seconds / SECONDS_PER_MINUTE,
            seconds % SECONDS_PER_MINUTE
        )
    } else {
        let rest = seconds % SECONDS_PER_HOUR;
        format!(
            "{}h {}m",
            seconds / SECONDS_PER_HOUR,
            rest / SECONDS_PER_MINUTE
        )
    }
}

pub fn plan_label(done: usize, total: usize, current: Option<&str>) -> String {
    let base = format!("Plan: {done} of {total} steps done");
    match current {
        Some(text) if !text.trim().is_empty() => format!("{base}: {text}"),
        _ => base,
    }
}

pub fn step_line(state_word: &str, text: &str) -> String {
    format!("{state_word}: {text}")
}

pub fn error_label(tag: &str) -> &'static str {
    match tag {
        "initialize-timeout"
        | "session-new-timeout"
        | "session-load-timeout"
        | "session-resume-timeout"
        | "startup-timeout" => "Startup timed out",
        "stop-timeout" => "Stop timed out",
        "sign-in-required" => "Sign-in required",
        "model-not-advertised" => "Model not available",
        "transport-closed" | "worker-closed" => "Connection closed",
        "request-rejected" => "Request rejected",
        "provider-unavailable" | "provider-disabled" | "unknown-provider" => "Provider unavailable",
        "invalid-folder" | "invalid-session-id" => "Invalid agent setting",
        _ => ERROR_GENERAL_LABEL,
    }
}

pub fn interrupted_label(stopped_by: Option<&str>) -> &'static str {
    match stopped_by {
        Some("agent") => STOPPED_GENERIC,
        _ => STOPPED_BY_PERSON,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b21_status_label_shows_elapsed_work_time() {
        assert_eq!(status_label(Duration::from_secs(0)), "Working for 0s");
        assert_eq!(status_label(Duration::from_secs(59)), "Working for 59s");
        assert_eq!(status_label(Duration::from_secs(60)), "Working for 1m 0s");
        assert_eq!(status_label(Duration::from_secs(3661)), "Working for 1h 1m");
    }

    #[test]
    fn b63_plan_label_gives_numbers_and_current_step_only_while_open() {
        let running = plan_label(1, 4, Some("Build it"));
        assert!(running.contains('1') && running.contains('4'));
        assert!(running.contains("Build it"));
        let done = plan_label(4, 4, None);
        assert!(done.contains('4'));
        assert!(!done.contains("Build it"));
        assert_eq!(plan_label(1, 4, Some("  ")), plan_label(1, 4, None));
    }

    #[test]
    fn b22_error_tag_has_a_label_and_unknown_tag_uses_the_general_label() {
        assert_eq!(error_label("transport-closed"), "Connection closed");
        assert_ne!(error_label("transport-closed"), ERROR_GENERAL_LABEL);
        assert_eq!(error_label("mystery-tag"), ERROR_GENERAL_LABEL);
    }

    #[test]
    fn b64_interrupted_label_names_person_and_waits_for_agent_reason() {
        assert_eq!(interrupted_label(None), STOPPED_BY_PERSON);
        assert_eq!(interrupted_label(Some("person")), STOPPED_BY_PERSON);
        assert_eq!(interrupted_label(Some("agent")), STOPPED_GENERIC);
    }

    #[test]
    fn nit_disclosure_mark_points_down_only_when_open() {
        assert_eq!(disclosure_mark(false), MARK_CLOSED);
        assert_eq!(disclosure_mark(true), MARK_OPEN);
        assert_ne!(disclosure_mark(true), disclosure_mark(false));
    }

    #[test]
    fn l12_command_sign_is_not_an_arrow() {
        assert_eq!(ICON_COMMAND, "$");
        assert!(!ICON_COMMAND.contains(['▸', '▾', '›']));
        assert_ne!(ICON_COMMAND, MARK_CLOSED);
        assert_ne!(ICON_COMMAND, MARK_OPEN);
    }
}
