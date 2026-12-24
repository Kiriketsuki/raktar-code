//! Pure typing hold state for new approval cards.

use std::collections::BTreeSet;
use std::time::Duration;

/// Delay after the last composer text change before a new card shows.
pub const APPROVAL_HOLD_DELAY: Duration = Duration::from_millis(1500);

/// Tracks which pending approval requests stay hidden while typing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApprovalHold {
    composer_focused: bool,
    last_text_change: Option<Duration>,
    shown: BTreeSet<String>,
    held: BTreeSet<String>,
}

impl ApprovalHold {
    /// Creates an empty hold state with an unfocused composer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns true while the composer has focus and typing is recent.
    pub fn is_hold_active(&self, now: Duration) -> bool {
        self.composer_focused
            && self
                .last_text_change
                .is_some_and(|changed| now.saturating_sub(changed) < APPROVAL_HOLD_DELAY)
    }

    /// Returns true when the given request is currently held back.
    pub fn is_held(&self, request_id: &str) -> bool {
        self.held.contains(request_id)
    }

    /// Returns the set of request identifiers currently held back.
    pub fn held_ids(&self) -> &BTreeSet<String> {
        &self.held
    }

    /// Returns whether the composer currently holds keyboard focus.
    pub fn composer_focused(&self) -> bool {
        self.composer_focused
    }

    /// Returns the reveal time when focused with at least one held request.
    pub fn next_deadline(&self) -> Option<Duration> {
        if self.held.is_empty() || !self.composer_focused {
            return None;
        }
        self.last_text_change
            .map(|changed| changed.saturating_add(APPROVAL_HOLD_DELAY))
    }

    /// Resets per-thread request state while keeping composer focus.
    pub fn on_thread_opened(&mut self) {
        self.shown.clear();
        self.held.clear();
        self.last_text_change = None;
    }

    /// Records a composer text change without hiding shown cards.
    pub fn on_text_changed(&mut self, now: Duration) {
        self.last_text_change = Some(now);
    }

    /// Updates composer focus and releases held requests on blur or expiry.
    pub fn on_composer_focus_changed(&mut self, focused: bool, now: Duration) -> bool {
        self.composer_focused = focused;
        if !focused {
            return self.release_all_held();
        }
        self.on_tick(now)
    }

    /// Releases all held requests before a send starts.
    pub fn on_send_started(&mut self) -> bool {
        self.release_all_held()
    }

    /// Reconciles pending requests and returns true if the held set changed.
    pub fn observe_pending(&mut self, pending_ids: &[String], now: Duration) -> bool {
        let previous_held = self.held.clone();
        let hold_active = self.is_hold_active(now);
        if !hold_active && !self.held.is_empty() {
            let _ = self.release_all_held();
        }
        let pending_set: BTreeSet<&str> = pending_ids.iter().map(String::as_str).collect();
        self.shown.retain(|id| pending_set.contains(id.as_str()));
        self.held.retain(|id| pending_set.contains(id.as_str()));
        for id in pending_ids {
            if self.shown.contains(id.as_str()) || self.held.contains(id.as_str()) {
                continue;
            }
            if hold_active {
                self.held.insert(id.clone());
            } else {
                self.shown.insert(id.clone());
            }
        }
        self.held != previous_held
    }

    /// Releases held requests once the hold delay has elapsed.
    pub fn on_tick(&mut self, now: Duration) -> bool {
        if !self.held.is_empty() && !self.is_hold_active(now) {
            return self.release_all_held();
        }
        false
    }

    fn release_all_held(&mut self) -> bool {
        let had_held = !self.held.is_empty();
        self.shown.extend(std::mem::take(&mut self.held));
        self.last_text_change = None;
        had_held
    }
}

#[cfg(test)]
#[path = "approval_hold_tests.rs"]
mod tests;
