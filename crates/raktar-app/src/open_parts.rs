#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenParts {
    stack: Vec<String>,
    repeat_blocked: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EscapeOutcome {
    NotConsumed,
    Consumed,
    ClosedTop(String),
}
impl OpenParts {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(self, part: impl Into<String>) -> Self {
        let mut next = self;
        next.stack.push(part.into());
        next
    }
    pub fn top(&self) -> Option<&str> {
        self.stack.last().map(String::as_str)
    }
    pub fn len(&self) -> usize {
        self.stack.len()
    }
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
    pub fn escape(self, is_repeat: bool) -> (Self, EscapeOutcome) {
        if is_repeat {
            let outcome = if self.repeat_blocked || !self.stack.is_empty() {
                EscapeOutcome::Consumed
            } else {
                EscapeOutcome::NotConsumed
            };
            return (self, outcome);
        }
        self.fresh_escape()
    }
    fn fresh_escape(mut self) -> (Self, EscapeOutcome) {
        self.repeat_blocked = false;
        if let Some(part) = self.stack.pop() {
            self.repeat_blocked = true;
            return (self, EscapeOutcome::ClosedTop(part));
        }
        (self, EscapeOutcome::NotConsumed)
    }
}
