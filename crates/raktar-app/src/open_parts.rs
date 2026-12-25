pub const FRAME_OVERLAY_SUFFIX: &str = "-overlay";

pub fn is_frame_overlay(part: &str) -> bool {
    part.ends_with(FRAME_OVERLAY_SUFFIX)
}

fn first_non_overlay_index(stack: &[OpenPart]) -> usize {
    stack
        .iter()
        .position(|item| !is_frame_overlay(&item.id))
        .unwrap_or(stack.len())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenPart {
    id: String,
    busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenParts {
    stack: Vec<OpenPart>,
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

    pub fn open(self, part: impl Into<String>) -> Self {
        let id = part.into();
        let mut next = self.remove(&id);
        let entry = OpenPart { id, busy: false };
        if is_frame_overlay(&entry.id) {
            let pos = first_non_overlay_index(&next.stack);
            next.stack.insert(pos, entry);
        } else {
            next.stack.push(entry);
        }
        next
    }

    pub fn open_above(self, part: impl Into<String>, anchor: &str) -> Self {
        let id = part.into();
        let mut next = self.remove(&id);
        let entry = OpenPart { id, busy: false };
        if is_frame_overlay(&entry.id) {
            let pos = first_non_overlay_index(&next.stack);
            next.stack.insert(pos, entry);
            return next;
        }
        if let Some(pos) = next.stack.iter().position(|item| item.id == anchor) {
            let min_pos = first_non_overlay_index(&next.stack);
            next.stack.insert((pos + 1).max(min_pos), entry);
        } else {
            next.stack.push(entry);
        }
        next
    }

    pub fn has_part_above(&self, anchor: &str, ignored: &[&str]) -> bool {
        let Some(pos) = self.stack.iter().position(|item| item.id == anchor) else {
            return false;
        };
        self.stack
            .get(pos + 1..)
            .unwrap_or(&[])
            .iter()
            .any(|item| !ignored.contains(&item.id.as_str()))
    }

    pub fn remove(self, part: &str) -> Self {
        let stack = self
            .stack
            .into_iter()
            .filter(|entry| entry.id != part)
            .collect();
        Self {
            stack,
            repeat_blocked: self.repeat_blocked,
        }
    }

    pub fn set_busy(self, part: &str, busy: bool) -> Self {
        let stack = self
            .stack
            .into_iter()
            .map(|entry| {
                if entry.id == part {
                    OpenPart { busy, ..entry }
                } else {
                    entry
                }
            })
            .collect();
        Self {
            stack,
            repeat_blocked: self.repeat_blocked,
        }
    }

    pub fn top(&self) -> Option<&str> {
        self.stack.last().map(|entry| entry.id.as_str())
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn part_ids(&self) -> impl Iterator<Item = &str> {
        self.stack.iter().map(|part| part.id.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn escape_is_free(&self, is_repeat: bool) -> bool {
        self.stack.is_empty() && !(is_repeat && self.repeat_blocked)
    }

    pub fn escape(self, is_repeat: bool) -> (Self, EscapeOutcome) {
        if is_repeat {
            return self.repeat_escape();
        }
        self.fresh_escape()
    }

    fn repeat_escape(self) -> (Self, EscapeOutcome) {
        let outcome = if self.repeat_blocked || !self.stack.is_empty() {
            EscapeOutcome::Consumed
        } else {
            EscapeOutcome::NotConsumed
        };
        (self, outcome)
    }

    fn fresh_escape(mut self) -> (Self, EscapeOutcome) {
        self.repeat_blocked = false;
        if self.stack.is_empty() {
            return (self, EscapeOutcome::NotConsumed);
        }
        let busy = self.stack.last().is_some_and(|entry| entry.busy);
        self.repeat_blocked = true;
        if busy {
            return (self, EscapeOutcome::Consumed);
        }
        if let Some(entry) = self.stack.pop() {
            return (self, EscapeOutcome::ClosedTop(entry.id));
        }
        (self, EscapeOutcome::Consumed)
    }
}
