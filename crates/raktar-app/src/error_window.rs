//! Error dialog of spec 08 B5, E3 and the running app error text.

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement,
    Render, Role, StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};

use crate::error_notice::ErrorOrigin;
use crate::main_window::{AppRuntime, body_text, current_theme, heading_text};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, ERROR_DIALOG_HEIGHT, ERROR_DIALOG_PADDING,
    ERROR_DIALOG_WIDTH, TEXT_SIZE_BODY,
};

/// Error dialog view with the message and one quit control. Spec 08 B5 and E3.
pub struct ErrorDialog {
    origin: ErrorOrigin,
    message: String,
    quit_focus: gpui::FocusHandle,
}

impl ErrorDialog {
    pub fn new(message: String, origin: ErrorOrigin, cx: &mut Context<Self>) -> Self {
        crate::app_log_writer::log_event("error_window", &[("origin", origin_tag(origin))]);
        Self {
            origin,
            message,
            quit_focus: cx.focus_handle(),
        }
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.on_window_should_close(cx, |_window, cx| {
            cx.quit();
            true
        });
        window.set_window_title(texts::APP_DISPLAY_NAME);
        window.focus(&self.quit_focus, cx);
    }
}

impl Render for ErrorDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        let quit_click =
            cx.listener(|_this: &mut ErrorDialog, _: &ClickEvent, _window, cx| cx.quit());
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(CONTENT_GAP))
            .p(px(ERROR_DIALOG_PADDING))
            .bg(rgb(theme.palette.background))
            .child(heading_text(&theme, texts::error_heading(self.origin)))
            .child(body_text(&theme, self.message.clone()))
            .child(body_text(&theme, log_folder_line()))
            .child(
                div()
                    .id("error-dialog-quit")
                    .track_focus(&self.quit_focus)
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(texts::QUIT_ARIA_LABEL)
                    .px(px(CONTROL_PADDING_X))
                    .py(px(CONTROL_PADDING_Y))
                    .border_1()
                    .border_color(rgb(theme.palette.border))
                    .rounded_sm()
                    .text_size(px(TEXT_SIZE_BODY))
                    .text_color(rgb(theme.palette.foreground))
                    .on_click(quit_click)
                    .child(texts::QUIT_LABEL),
            )
    }
}

/// Open the small app error dialog, then quit when the person closes it. Spec 08 B5, E3.
pub fn open_error_window(cx: &mut App, origin: ErrorOrigin, message: String) {
    if cx.has_global::<AppRuntime>() {
        let runtime = cx.global_mut::<AppRuntime>();
        if runtime.fatal_shown {
            return;
        }
        runtime.fatal_shown = true;
    }
    let bounds = Bounds::centered(
        None,
        size(px(ERROR_DIALOG_WIDTH), px(ERROR_DIALOG_HEIGHT)),
        cx,
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(texts::APP_DISPLAY_NAME.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(move |cx| ErrorDialog::new(message, origin, cx));
        view.update(cx, |dialog, cx| dialog.install(window, cx));
        view
    });
    cx.spawn(async move |cx| {
        if opened.await.is_err() {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

fn origin_tag(origin: ErrorOrigin) -> &'static str {
    match origin {
        ErrorOrigin::Startup => "startup",
        ErrorOrigin::Running => "running",
    }
}

fn log_folder_line() -> String {
    match crate::storage::app_data_dir() {
        Ok(state_home) => format!(
            "Log files: {}",
            crate::app_log::log_folder(&state_home).display()
        ),
        Err(_) => String::from("Log files folder is unavailable."),
    }
}

#[cfg(test)]
mod tests {
    use super::log_folder_line;

    #[test]
    fn b56_a30_error_window_names_log_folder() {
        let line = log_folder_line();
        let state_home = crate::storage::app_data_dir().expect("app state home");
        let expected = crate::app_log::log_folder(&state_home);
        let expected_text = expected.display().to_string();
        assert!(line.contains(expected_text.as_str()));
    }
}
