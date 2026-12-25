//! Pure Tab cycling rules for the sidebar overlay.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarOverlayFocus {
    NewThread,
    Row(usize),
    Discard(usize),
    Settings,
    Undo,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarOverlayState {
    pub new_enabled: bool,
    pub row_count: usize,
    pub has_undo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarOverlayStep {
    NewThread,
    Row(usize),
    Discard(usize),
    Settings,
    Undo,
}

/// Compute the next Tab or Shift+Tab target inside the sidebar overlay.
pub const fn next_sidebar_overlay_step(
    current: SidebarOverlayFocus,
    current_row_can_discard: bool,
    backwards: bool,
    state: SidebarOverlayState,
) -> SidebarOverlayStep {
    match current {
        SidebarOverlayFocus::Row(index) => {
            step_from_row(index, current_row_can_discard, backwards, state)
        }
        SidebarOverlayFocus::Discard(index) => step_from_discard(index, backwards, state),
        SidebarOverlayFocus::NewThread if backwards => step_backward_tail(state),
        SidebarOverlayFocus::NewThread => step_forward_rows_or_settings(state),
        SidebarOverlayFocus::Settings => step_from_settings(backwards, state),
        SidebarOverlayFocus::Undo if backwards => SidebarOverlayStep::Settings,
        SidebarOverlayFocus::Undo => step_forward_from_start(state),
        SidebarOverlayFocus::Other if backwards => step_backward_tail(state),
        SidebarOverlayFocus::Other => step_forward_from_start(state),
    }
}

const fn step_from_row(
    index: usize,
    current_row_can_discard: bool,
    backwards: bool,
    state: SidebarOverlayState,
) -> SidebarOverlayStep {
    if !backwards && current_row_can_discard {
        return SidebarOverlayStep::Discard(index);
    }
    if backwards {
        if index > 0 {
            SidebarOverlayStep::Row(index - 1)
        } else if state.new_enabled {
            SidebarOverlayStep::NewThread
        } else {
            step_backward_tail(state)
        }
    } else if index + 1 < state.row_count {
        SidebarOverlayStep::Row(index + 1)
    } else {
        SidebarOverlayStep::Settings
    }
}

const fn step_from_discard(
    index: usize,
    backwards: bool,
    state: SidebarOverlayState,
) -> SidebarOverlayStep {
    if backwards {
        SidebarOverlayStep::Row(index)
    } else if index + 1 < state.row_count {
        SidebarOverlayStep::Row(index + 1)
    } else {
        SidebarOverlayStep::Settings
    }
}

const fn step_from_settings(backwards: bool, state: SidebarOverlayState) -> SidebarOverlayStep {
    if backwards {
        if state.row_count > 0 {
            SidebarOverlayStep::Row(state.row_count - 1)
        } else if state.new_enabled {
            SidebarOverlayStep::NewThread
        } else {
            step_backward_tail(state)
        }
    } else if state.has_undo {
        SidebarOverlayStep::Undo
    } else {
        step_forward_from_start(state)
    }
}

const fn step_forward_from_start(state: SidebarOverlayState) -> SidebarOverlayStep {
    if state.new_enabled {
        SidebarOverlayStep::NewThread
    } else {
        step_forward_rows_or_settings(state)
    }
}

const fn step_forward_rows_or_settings(state: SidebarOverlayState) -> SidebarOverlayStep {
    if state.row_count > 0 {
        SidebarOverlayStep::Row(0)
    } else {
        SidebarOverlayStep::Settings
    }
}

const fn step_backward_tail(state: SidebarOverlayState) -> SidebarOverlayStep {
    if state.has_undo {
        SidebarOverlayStep::Undo
    } else {
        SidebarOverlayStep::Settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(new_enabled: bool, row_count: usize, has_undo: bool) -> SidebarOverlayState {
        SidebarOverlayState {
            new_enabled,
            row_count,
            has_undo,
        }
    }

    #[test]
    fn full_forward_cycle_with_rows_discard_and_undo() {
        let s = state(true, 2, true);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::NewThread, false, false, s),
            SidebarOverlayStep::Row(0)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(0), true, false, s),
            SidebarOverlayStep::Discard(0)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Discard(0), false, false, s),
            SidebarOverlayStep::Row(1)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(1), false, false, s),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, false, s),
            SidebarOverlayStep::Undo
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Undo, false, false, s),
            SidebarOverlayStep::NewThread
        );
    }

    #[test]
    fn full_backward_cycle_with_rows_discard_and_undo() {
        let s = state(true, 2, true);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::NewThread, false, true, s),
            SidebarOverlayStep::Undo
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Undo, false, true, s),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, true, s),
            SidebarOverlayStep::Row(1)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Discard(1), false, true, s),
            SidebarOverlayStep::Row(1)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(1), true, true, s),
            SidebarOverlayStep::Row(0)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(0), true, true, s),
            SidebarOverlayStep::NewThread
        );
    }

    #[test]
    fn discard_on_last_row_steps_to_settings() {
        let s = state(true, 2, false);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(1), true, false, s),
            SidebarOverlayStep::Discard(1)
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Discard(1), false, false, s),
            SidebarOverlayStep::Settings
        );
    }

    #[test]
    fn zero_rows_and_disabled_new_thread_wrap_cleanly() {
        let s = state(false, 0, false);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::NewThread, false, false, s),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::NewThread, false, true, s),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, false, s),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, true, s),
            SidebarOverlayStep::Settings
        );

        let with_undo = state(false, 0, true);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, true, with_undo),
            SidebarOverlayStep::Undo
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Undo, false, false, with_undo),
            SidebarOverlayStep::Settings
        );

        let only_new = state(true, 0, false);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, true, only_new),
            SidebarOverlayStep::NewThread
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, false, only_new),
            SidebarOverlayStep::NewThread
        );
    }

    #[test]
    fn disabled_new_thread_with_rows_skips_new_button() {
        let s = state(false, 2, true);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(0), false, true, s),
            SidebarOverlayStep::Undo
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Undo, false, false, s),
            SidebarOverlayStep::Row(0)
        );
        let no_undo = state(false, 2, false);
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Row(0), false, true, no_undo),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(SidebarOverlayFocus::Settings, false, false, no_undo),
            SidebarOverlayStep::Row(0)
        );
    }

    #[test]
    fn other_focus_enters_start_forward_and_tail_backward() {
        assert_eq!(
            next_sidebar_overlay_step(
                SidebarOverlayFocus::Other,
                false,
                false,
                state(true, 2, true)
            ),
            SidebarOverlayStep::NewThread
        );
        assert_eq!(
            next_sidebar_overlay_step(
                SidebarOverlayFocus::Other,
                false,
                false,
                state(false, 2, true)
            ),
            SidebarOverlayStep::Row(0)
        );
        assert_eq!(
            next_sidebar_overlay_step(
                SidebarOverlayFocus::Other,
                false,
                false,
                state(false, 0, true)
            ),
            SidebarOverlayStep::Settings
        );
        assert_eq!(
            next_sidebar_overlay_step(
                SidebarOverlayFocus::Other,
                false,
                true,
                state(true, 2, true)
            ),
            SidebarOverlayStep::Undo
        );
        assert_eq!(
            next_sidebar_overlay_step(
                SidebarOverlayFocus::Other,
                false,
                true,
                state(true, 2, false)
            ),
            SidebarOverlayStep::Settings
        );
    }
}
