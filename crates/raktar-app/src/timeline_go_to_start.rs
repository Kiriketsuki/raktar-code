//! Pure go-to-start state for timeline Home across older history pages (spec 11 A23).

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
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GoToStartState {
    active: bool,
}

impl GoToStartState {
    pub const fn new() -> Self {
        Self { active: false }
    }

    pub const fn is_active(self) -> bool {
        self.active
    }

    pub fn start(&mut self, has_older: bool, loading: bool, failed: bool) -> GoToStartAction {
        if !has_older || failed {
            self.active = false;
            return GoToStartAction::ScrollToFirstItem;
        }
        self.active = true;
        if loading {
            GoToStartAction::None
        } else {
            GoToStartAction::RequestNextPage
        }
    }

    pub fn on_page_arrived(
        &mut self,
        has_older: bool,
        loading: bool,
        repeated_empty_token: bool,
    ) -> GoToStartAction {
        if !self.active {
            return GoToStartAction::None;
        }
        if repeated_empty_token {
            self.active = false;
            return GoToStartAction::None;
        }
        if !has_older {
            self.active = false;
            return GoToStartAction::ScrollToFirstItem;
        }
        if loading {
            GoToStartAction::None
        } else {
            GoToStartAction::RequestNextPage
        }
    }

    pub fn cancel(&mut self, _reason: GoToStartCancelReason) -> bool {
        let was_active = self.active;
        self.active = false;
        was_active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_without_older_pages_scrolls_immediately_and_ends() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(false, false, false),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());
    }

    #[test]
    fn start_loads_pages_one_by_one_and_ends_at_first_item() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(true, false, false),
            GoToStartAction::RequestNextPage
        );
        assert!(state.is_active());

        // Never requests a second page while one is already loading.
        assert_eq!(state.start(true, true, false), GoToStartAction::None);
        assert_eq!(
            state.on_page_arrived(true, true, false),
            GoToStartAction::None
        );

        assert_eq!(
            state.on_page_arrived(true, false, false),
            GoToStartAction::RequestNextPage
        );
        assert!(state.is_active());

        assert_eq!(
            state.on_page_arrived(true, false, false),
            GoToStartAction::RequestNextPage
        );
        assert!(state.is_active());

        assert_eq!(
            state.on_page_arrived(false, false, false),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());
        assert_eq!(
            state.on_page_arrived(true, false, false),
            GoToStartAction::None
        );
    }

    #[test]
    fn start_while_loading_waits_for_in_flight_page() {
        let mut state = GoToStartState::new();
        assert_eq!(state.start(true, true, false), GoToStartAction::None);
        assert!(state.is_active());
        assert_eq!(
            state.on_page_arrived(true, false, false),
            GoToStartAction::RequestNextPage
        );
    }

    #[test]
    fn failed_or_repeated_empty_page_stops_without_endless_requests() {
        let mut state = GoToStartState::new();
        assert_eq!(
            state.start(true, false, true),
            GoToStartAction::ScrollToFirstItem
        );
        assert!(!state.is_active());

        assert_eq!(
            state.start(true, false, false),
            GoToStartAction::RequestNextPage
        );
        assert_eq!(
            state.on_page_arrived(true, false, true),
            GoToStartAction::None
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
        ];
        for reason in reasons {
            let mut state = GoToStartState::new();
            assert_eq!(
                state.start(true, false, false),
                GoToStartAction::RequestNextPage
            );
            assert!(state.is_active());
            assert!(state.cancel(reason));
            assert!(!state.is_active());
            assert!(!state.cancel(reason));
            assert_eq!(
                state.on_page_arrived(true, false, false),
                GoToStartAction::None
            );
            assert_eq!(
                state.on_page_arrived(false, false, false),
                GoToStartAction::None
            );
        }
    }
}
