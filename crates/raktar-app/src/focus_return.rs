use gpui::{App, FocusHandle, Window};

use crate::control_look::{
    ApprovalActionStamp, approval_action_stamp, record_keyboard_focus_step, window_composer_focus,
    window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;

#[derive(Default)]
pub(crate) struct FocusReturn {
    previous: Option<FocusHandle>,
    origin: FocusOrigin,
    approval_stamp: Option<ApprovalActionStamp>,
}

impl FocusReturn {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn remember(&mut self, window: &Window, cx: &App) {
        let previous = window.focused(cx);
        self.origin = window_focus_origin(window, cx);
        self.approval_stamp = previous
            .as_ref()
            .and_then(|handle| approval_action_stamp(window, handle, cx));
        self.previous = previous;
    }

    pub(crate) fn restore(&mut self, window: &mut Window, cx: &mut App) {
        let (previous, origin, stamp) = self.take_saved();
        let Some(previous) = previous else {
            return;
        };
        if let Some(saved_stamp) = stamp {
            self.restore_approval(previous, origin, saved_stamp, true, None, window, cx);
            return;
        }
        if previous.is_rendered(window) {
            focus_with_origin(&previous, origin, window, cx);
        }
    }

    /// Restore the remembered focus even when the target renders again after the close.
    pub(crate) fn restore_or(&mut self, fallback: &FocusHandle, window: &mut Window, cx: &mut App) {
        let (previous, origin, stamp) = self.take_saved();
        match (previous, stamp) {
            (Some(previous), Some(saved_stamp)) => {
                self.restore_approval(
                    previous,
                    origin,
                    saved_stamp,
                    false,
                    Some(fallback),
                    window,
                    cx,
                );
            }
            (Some(previous), None) => focus_with_origin(&previous, origin, window, cx),
            (None, _) => window.focus(fallback, cx),
        }
    }

    pub(crate) fn restore_visible_or(
        &mut self,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (previous, origin, stamp) = self.take_saved();
        match (previous, stamp) {
            (Some(previous), Some(saved_stamp)) => {
                self.restore_approval(
                    previous,
                    origin,
                    saved_stamp,
                    true,
                    Some(fallback),
                    window,
                    cx,
                );
            }
            (Some(previous), None) if previous.is_rendered(window) => {
                focus_with_origin(&previous, origin, window, cx);
            }
            _ => window.focus(fallback, cx),
        }
    }

    /// On window resize alone, never move focus back to Approve or Decline: go to composer.
    pub(crate) fn restore_after_resize(
        &mut self,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (previous, origin, stamp) = self.take_saved();
        if stamp.is_some() {
            focus_composer_or(Some(fallback), window, cx);
            return;
        }
        match previous {
            Some(previous) => focus_with_origin(&previous, origin, window, cx),
            None => window.focus(fallback, cx),
        }
    }

    fn take_saved(
        &mut self,
    ) -> (
        Option<FocusHandle>,
        FocusOrigin,
        Option<ApprovalActionStamp>,
    ) {
        let previous = self.previous.take();
        let origin = self.origin;
        self.origin = FocusOrigin::Pointer;
        let stamp = self.approval_stamp.take();
        (previous, origin, stamp)
    }

    #[allow(clippy::too_many_arguments)]
    fn restore_approval(
        &self,
        previous: FocusHandle,
        origin: FocusOrigin,
        saved_stamp: ApprovalActionStamp,
        require_rendered: bool,
        fallback: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let unchanged = approval_action_stamp(window, &previous, cx).as_ref() == Some(&saved_stamp);
        let can_focus = !require_rendered || previous.is_rendered(window);
        if unchanged && can_focus {
            window.focus(&previous, cx);
            if origin == FocusOrigin::Keyboard
                || window_focus_origin(window, cx) == FocusOrigin::Keyboard
            {
                record_keyboard_focus_step(window, cx);
            }
            return;
        }
        focus_composer_or(fallback, window, cx);
    }
}

fn focus_with_origin(
    handle: &FocusHandle,
    saved_origin: FocusOrigin,
    window: &mut Window,
    cx: &mut App,
) {
    window.focus(handle, cx);
    if saved_origin == FocusOrigin::Keyboard {
        record_keyboard_focus_step(window, cx);
    }
}

fn focus_composer_or(fallback: Option<&FocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(composer) = window_composer_focus(window, cx)
        && composer.is_rendered(window)
    {
        window.focus(&composer, cx);
        return;
    }
    if let Some(fallback) = fallback {
        window.focus(fallback, cx);
    }
}
