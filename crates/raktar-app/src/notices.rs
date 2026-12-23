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
pub struct Notice {
    pub id: String,
    pub kind: NoticeKind,
    pub text: String,
    pub end: NoticeEnd,
    pub remaining: Duration,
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
        }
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
    pub fn pauses(&self, id: &str) -> bool {
        !self.window_active
            || self.pointer_on.as_deref() == Some(id)
            || self.focus_on.as_deref() == Some(id)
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
        next.notices.insert(0, notice);
        next.notices.truncate(MAX_VISIBLE_NOTICES);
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
    pub fn next_expiry(&self) -> Option<Duration> {
        self.notices
            .iter()
            .filter(|notice| notice.is_timed())
            .map(|notice| notice.remaining)
            .min()
    }
}
