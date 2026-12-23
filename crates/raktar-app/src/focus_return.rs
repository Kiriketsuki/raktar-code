use gpui::{App, FocusHandle, Window};

#[derive(Default)]
pub(crate) struct FocusReturn {
    previous: Option<FocusHandle>,
}

impl FocusReturn {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn remember(&mut self, window: &Window, cx: &App) {
        self.previous = window.focused(cx);
    }

    pub(crate) fn restore(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(previous) = self.previous.take()
            && previous.is_rendered(window)
        {
            window.focus(&previous, cx);
        }
    }
}
