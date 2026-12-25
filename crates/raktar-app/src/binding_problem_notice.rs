//! Notice tracker for unreadable keyboard binding rules of spec 15 B159 and A43.

use crate::environment_bindings::KeyboardBindingProblem;
use crate::notices::{Notice, NoticeKind};

pub const UNREADABLE_BINDING_NOTICE_ID: &str = "keyboard-bindings-unreadable-rule";
const UNREADABLE_BINDING_NOTICE_PREFIX: &str = "An unreadable keyboard binding was ignored: ";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindingProblemNoticeTracker {
    last_notified_message: Option<String>,
}

impl BindingProblemNoticeTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe_live(&mut self, problems: &[KeyboardBindingProblem]) -> Option<Notice> {
        let Some(problem) = problems.first() else {
            self.last_notified_message = None;
            return None;
        };
        if self.last_notified_message.as_deref() == Some(problem.message.as_str()) {
            return None;
        }
        self.last_notified_message = Some(problem.message.clone());
        let text = format!("{UNREADABLE_BINDING_NOTICE_PREFIX}{}", problem.message);
        Some(Notice::timed(
            UNREADABLE_BINDING_NOTICE_ID,
            NoticeKind::Warning,
            text,
        ))
    }
}
