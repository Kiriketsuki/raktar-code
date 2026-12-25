use std::fmt;
use std::time::Duration;

pub const NOTICE_DURATION: Duration = Duration::from_secs(5);
pub const MAX_VISIBLE_NOTICES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeEnd {
    AfterFiveSeconds,
    UntilRemoved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeActionButton {
    pub id: String,
    pub label: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub kind: NoticeKind,
    pub text: String,
    pub end: NoticeEnd,
    pub remaining: Duration,
    pub copy_text: Option<String>,
    pub reason: Option<String>,
    pub action: Option<NoticeActionButton>,
}

impl fmt::Debug for Notice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print notice text, copy payloads or raw reasons in debug output.
        formatter
            .debug_struct("Notice")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("end", &self.end)
            .field("remaining", &self.remaining)
            .field("has_copy_text", &self.copy_text.is_some())
            .field("has_reason", &self.reason.is_some())
            .field("reason_len", &self.reason.as_ref().map(String::len))
            .field("has_action", &self.action.is_some())
            .finish()
    }
}

impl Notice {
    pub fn timed(id: impl Into<String>, kind: NoticeKind, text: impl Into<String>) -> Self {
        Self::new(id, kind, text, NoticeEnd::AfterFiveSeconds, NOTICE_DURATION)
    }

    pub fn until_removed(id: impl Into<String>, kind: NoticeKind, text: impl Into<String>) -> Self {
        Self::new(id, kind, text, NoticeEnd::UntilRemoved, Duration::ZERO)
    }

    fn new(
        id: impl Into<String>,
        kind: NoticeKind,
        text: impl Into<String>,
        end: NoticeEnd,
        remaining: Duration,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            text: text.into(),
            end,
            remaining,
            copy_text: None,
            reason: None,
            action: None,
        }
    }

    pub fn with_copy(mut self, text: impl Into<String>) -> Self {
        self.copy_text = Some(text.into());
        self
    }

    pub fn with_action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.action = Some(NoticeActionButton {
            id: id.into(),
            label: label.into(),
        });
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        if self.kind == NoticeKind::Error {
            let raw = reason.into();
            if !raw.trim().is_empty() {
                self.reason = Some(raw);
            }
        }
        self
    }

    pub fn copy_reason(&self) -> Option<&str> {
        if self.kind != NoticeKind::Error || self.copy_text.is_some() {
            return None;
        }
        self.reason
            .as_deref()
            .filter(|reason| !reason.trim().is_empty())
    }
    pub const fn is_timed(&self) -> bool {
        matches!(self.end, NoticeEnd::AfterFiveSeconds)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticePause {
    pub pointer_on: Option<String>,
    pub focus_on: Option<String>,
    pub window_active: bool,
}

impl NoticePause {
    pub const fn active() -> Self {
        Self {
            pointer_on: None,
            focus_on: None,
            window_active: true,
        }
    }

    pub fn holds(&self, id: &str) -> bool {
        self.pointer_on.as_deref() == Some(id) || self.focus_on.as_deref() == Some(id)
    }

    pub fn pauses(&self, id: &str) -> bool {
        !self.window_active || self.holds(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoticeList {
    notices: Vec<Notice>,
    last_time: Option<Duration>,
}

impl NoticeList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    pub fn push(self, notice: Notice, now: Duration, pause: &NoticePause) -> Self {
        let mut next = self.advance(now, pause);
        next.last_time = Some(now);
        next.notices.retain(|existing| existing.id != notice.id);
        let mut notice = notice;
        if notice.is_timed() {
            notice.remaining = NOTICE_DURATION;
        }
        next.notices.insert(0, notice);
        if next.notices.len() > MAX_VISIBLE_NOTICES {
            next.drop_oldest_for_limit(pause);
        }
        next
    }

    pub fn remove(self, id: &str) -> Self {
        let notices = self
            .notices
            .into_iter()
            .filter(|notice| notice.id.as_str() != id)
            .collect();
        Self {
            notices,
            last_time: self.last_time,
        }
    }

    pub fn advance(mut self, now: Duration, pause: &NoticePause) -> Self {
        let elapsed = match self.last_time {
            Some(last) => now.saturating_sub(last),
            None => Duration::ZERO,
        };
        self.last_time = Some(now);
        if elapsed.is_zero() {
            return self;
        }
        for notice in &mut self.notices {
            if notice.is_timed() && !pause.pauses(&notice.id) {
                notice.remaining = notice.remaining.saturating_sub(elapsed);
            }
        }
        self.notices
            .retain(|notice| !notice.is_timed() || !notice.remaining.is_zero());
        self
    }

    pub fn next_expiry(&self, pause: &NoticePause) -> Option<Duration> {
        self.notices
            .iter()
            .filter(|notice| notice.is_timed() && !pause.pauses(&notice.id))
            .map(|notice| notice.remaining)
            .min()
    }

    fn drop_oldest_for_limit(&mut self, pause: &NoticePause) {
        let Some(victim) = self.victim_index(pause) else {
            return;
        };
        self.notices = self
            .notices
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != victim)
            .map(|(_, notice)| notice.clone())
            .collect();
    }

    fn victim_index(&self, pause: &NoticePause) -> Option<usize> {
        let oldest_unheld =
            self.oldest_index(|notice| notice.is_timed() && !pause.holds(&notice.id));
        if oldest_unheld.is_some() {
            return oldest_unheld;
        }
        let oldest_timed = self.oldest_index(|notice| notice.is_timed());
        if oldest_timed.is_some() {
            return oldest_timed;
        }
        self.oldest_index(|_| true)
    }

    fn oldest_index(&self, keep: impl Fn(&Notice) -> bool) -> Option<usize> {
        self.notices
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, notice)| keep(notice))
            .map(|(index, _)| index)
            .max()
    }
}
