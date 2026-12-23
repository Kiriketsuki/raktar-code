use gpui::{App, FocusHandle, Window};

#[derive(Default)]
pub struct FocusReturn {
    previous: Option<FocusHandle>,
}

impl FocusReturn {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn remember(&mut self, window: &Window, cx: &App) {
        self.previous = window.focused(cx);
    }

    pub fn restore(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(previous) = self.previous.take()
            && previous.is_rendered(window)
        {
            window.focus(&previous, cx);
        }
    }
}
