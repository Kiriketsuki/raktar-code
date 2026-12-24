//! User-facing texts of the failed run notice of spec 13 B47.

pub const NOTICE_ID: &str = "run-failure-notice";
pub const TEXT_ID: &str = "run-failure-notice-text";
pub const CLOSE_ID: &str = "run-failure-notice-close";
pub const CLOSE_LABEL: &str = "Close";
pub const CLOSE_ARIA_LABEL: &str = "Close run failure notice";
pub const COPY_ID: &str = "run-failure-notice-copy";
pub const COPY_LABEL: &str = "Copy";
pub const COPY_ARIA_LABEL: &str = "Copy failure reason";
pub const NO_REASON_TEXT: &str = "The run failed.";
pub const PREFIX: &str = "The run failed: ";
pub const SEPARATOR: &str = ": ";
pub const ELLIPSIS: &str = "...";
pub const DISPLAY_MAX_CHARS: usize = 160;

pub fn notice_text(reason: Option<&str>) -> String {
    match reason {
        Some(reason) => format!("{PREFIX}{reason}"),
        None => NO_REASON_TEXT.to_string(),
    }
}

pub fn display_text(full: &str) -> String {
    if full.chars().count() <= DISPLAY_MAX_CHARS {
        return full.to_string();
    }
    let keep = DISPLAY_MAX_CHARS.saturating_sub(ELLIPSIS.chars().count());
    let cut: String = full.chars().take(keep).collect();
    format!("{cut}{ELLIPSIS}")
}
