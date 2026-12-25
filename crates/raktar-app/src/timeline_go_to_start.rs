//! Pure go-to-start state for timeline Home across older history pages (spec 11 A23).

use std::collections::BTreeSet;

/// Stop Home paging after this many consecutive pages that add no new rows.
pub const GO_TO_START_MAX_EMPTY_PAGES: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoToStartAction {
    None,
    RequestNextPage,
    ScrollToFirstItem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoToStartCancelReason {
    Wheel,
    Thumb,
    Track,
    Key,
    End,
    MessageSent,
    ThreadChanged,
    ConnectionLost,
    PageFailed,
    SnapshotReset,
    ManualLoad,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoToStartState {
    active: bool,
    seen_tokens: BTreeSet<String>,
    empty_pages: u8,
}

impl GoToStartState {
    pub const fn new() -> Self {
        Self {
            active: false,
            seen_tokens: BTreeSet::new(),
            empty_pages: 0,
        }
    }

    pub const fn is_active(&self) -> bool {
        self.active
    }

    pub fn start(
        &mut self,
        next_token: Option<&str>,
        loading: bool,
        failed: bool,
    ) -> GoToStartAction {
        self.reset();
        let Some(token) = next_token else {
            return GoToStartAction::ScrollToFirstItem;
        };
        if failed {
            return GoToStartAction::ScrollToFirstItem;
        }
        self.active = true;
        self.seen_tokens.insert(token.to_string());
        if loading {
            GoToStartAction::None
        } else {
            GoToStartAction::RequestNextPage
        }
    }

    pub fn on_page_arrived(
        &mut self,
        next_token: Option<&str>,
        loading: bool,
        rows_added: bool,
    ) -> GoToStartAction {
        if !self.active {
            return GoToStartAction::None;
        }
        let Some(token) = next_token else {
            self.reset();
            return GoToStartAction::ScrollToFirstItem;
        };
        if rows_added {
            self.empty_pages = 0;
        } else {
            self.empty_pages = self.empty_pages.saturating_add(1);
            if self.empty_pages >= GO_TO_START_MAX_EMPTY_PAGES {
                self.reset();
                return GoToStartAction::None;
            }
        }
        if !self.seen_tokens.insert(token.to_string()) {
            self.reset();
            return GoToStartAction::None;
        }
        if loading {
            GoToStartAction::None
        } else {
            GoToStartAction::RequestNextPage
        }
    }

    pub fn cancel(&mut self, _reason: GoToStartCancelReason) -> bool {
        let was_active = self.active;
        self.reset();
        was_active
    }

    fn reset(&mut self) {
        self.active = false;
        self.seen_tokens.clear();
        self.empty_pages = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_without_older_pages_scrolls_immediately_and_ends() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(None, false, false),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());
    }

    #[test]
    fn start_loads_pages_one_by_one_and_ends_at_first_item() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(Some("p1"), false, false),
            GoToStartAction::RequestNextPage
        );
        assert!(state.is_active());

        // Never requests a second page while one is already loading.
        assert_eq!(
            state.on_page_arrived(Some("p2"), true, true),
            GoToStartAction::None
        );

        let mut fresh = GoToStartState::new();
        assert_eq!(
            fresh.start(Some("p1"), false, false),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            fresh.on_page_arrived(Some("p2"), false, true),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            fresh.on_page_arrived(Some("p3"), false, true),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            fresh.on_page_arrived(None, false, true),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!fresh.is_active());
        assert_eq!(
            fresh.on_page_arrived(Some("p4"), false, true),
            GoToStartAction::None
        );
    }

    #[test]
    fn start_while_loading_waits_for_in_flight_page() {
        let mut state = GoToStartState::new();
        assert_eq!(state.start(Some("p1"), true, false), GoToStartAction::None);
        assert!(state.is_active());
        assert_eq!(
            state.on_page_arrived(Some("p2"), false, true),
            GoToStartAction::RequestNextPage
        );
    }

    #[test]
    fn failed_cycled_tokens_and_empty_pages_stop_without_endless_requests() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(Some("p1"), false, true),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());

        // 2-token cycle (p1 -> p2 -> p1) stops immediately.
        assert_eq!(
            state.start(Some("p1"), false, false),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            state.on_page_arrived(Some("p2"), false, true),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            state.on_page_arrived(Some("p1"), false, true),
            GoToStartAction::None
        );
        assert!(!state.is_active());

        // Consecutive empty pages with advancing tokens stop at the named cap.
        assert_eq!(
            state.start(Some("e0"), false, false),
            GoToStartAction::RequestNextPage
        );
        for step in 1..GO_TO_START_MAX_EMPTY_PAGES {
            let token = format!("e{step}");
            assert_eq!(
                state.on_page_arrived(Some(&token), false, false),
                GoToStartAction::RequestNextPage
            );
        }
        assert_eq!(
            state.on_page_arrived(Some("e-cap"), false, false),
            GoToStartAction::None
        );
        assert!(!state.is_active());
    }

    #[test]
    fn final_empty_page_at_cap_still_scrolls_to_first_item() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(Some("f0"), false, false),
            GoToStartAction::RequestNextPage
        );
        for step in 1..GO_TO_START_MAX_EMPTY_PAGES {
            let token = format!("f{step}");
            assert_eq!(
                state.on_page_arrived(Some(&token), false, false),
                GoToStartAction::RequestNextPage
            );
        }
        assert_eq!(
            state.on_page_arrived(None, false, false),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());
    }

    #[test]
    fn every_cancel_reason_ends_go_to_start_at_once() {
        let reasons = [
            GoToStartCancelReason::Wheel,
            GoToStartCancelReason::Thumb,
            GoToStartCancelReason::Track,
            GoToStartCancelReason::Key,
            GoToStartCancelReason::End,
            GoToStartCancelReason::MessageSent,
            GoToStartCancelReason::ThreadChanged,
            GoToStartCancelReason::ConnectionLost,
            GoToStartCancelReason::PageFailed,
            GoToStartCancelReason::SnapshotReset,
            GoToStartCancelReason::ManualLoad,
        ];
        for reason in reasons {
            let mut state = GoToStartState::new();
            assert_eq!(
                state.start(Some("p1"), false, false),
                GoToStartAction::RequestNextPage
            );
            assert!(state.is_active());
            assert!(state.cancel(reason));
            assert!(!state.is_active());
            assert!(!state.cancel(reason));
            assert_eq!(
                state.on_page_arrived(Some("p2"), false, true),
                GoToStartAction::None
            );
            assert_eq!(
                state.on_page_arrived(None, false, true),
                GoToStartAction::None
            );
        }
    }
}
