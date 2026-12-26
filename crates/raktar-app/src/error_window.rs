//! Error dialog of spec 08 B5, E3 and the running app error text.

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, Role, StatefulInteractiveElement, Styled, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};

use crate::app_lifecycle::claim_fatal_error;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, cycle_focus_handles,
    install_focus_origin, is_plain_tab_key, remove_window_focus_state, sync_focus_origin,
    window_focus_origin, with_window_focus_watcher,
};
use crate::error_notice::{ErrorOrigin, prepare_display_text};
use crate::main_window::current_theme;
use crate::main_window_boot::{labeled_body_text, labeled_heading_text};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, ERROR_DIALOG_HEIGHT, ERROR_DIALOG_PADDING,
    ERROR_DIALOG_WIDTH, TEXT_SIZE_BODY,
};

pub const ERROR_DIALOG_HEADING_ID: &str = "error-dialog-heading";
pub const ERROR_DIALOG_MESSAGE_ID: &str = "error-dialog-message";
pub const ERROR_DIALOG_LOG_FOLDER_ID: &str = "error-dialog-log-folder";
pub const ERROR_DIALOG_QUIT_ID: &str = "error-dialog-quit";
pub const ERROR_MESSAGE_MIN_HEIGHT: f32 = 44.0;
const ERROR_MESSAGE_SHRINK: f32 = 1.0;
const ERROR_LOG_FOLDER_SHRINK: f32 = 4.0;
const ERROR_LOG_FOLDER_MAX_HEIGHT: f32 = 48.0;
const ZERO_SIZE: f32 = 0.0;

/// Callback invoked when the error dialog quits the app.
pub type QuitAction = Arc<dyn Fn(&mut App) + Send + Sync + 'static>;

fn default_quit_action() -> QuitAction {
    Arc::new(|cx: &mut App| cx.quit())
}

/// Error dialog view with the message and one quit control. Spec 08 B5 and E3.
pub struct ErrorDialog {
    origin: ErrorOrigin,
    message: String,
    log_folder: String,
    root_focus: gpui::FocusHandle,
    quit_focus: gpui::FocusHandle,
    on_quit: QuitAction,
}

impl ErrorDialog {
    pub fn new(message: String, origin: ErrorOrigin, cx: &mut Context<Self>) -> Self {
        Self::with_quit(message, origin, default_quit_action(), cx)
    }

    pub fn with_quit(
        message: String,
        origin: ErrorOrigin,
        on_quit: QuitAction,
        cx: &mut Context<Self>,
    ) -> Self {
        install_focus_origin(cx);
        crate::app_log_writer::log_event("error_window", &[("origin", origin_tag(origin))]);
        Self {
            origin,
            message,
            log_folder: log_folder_line(),
            root_focus: cx.focus_handle(),
            quit_focus: control_focus_handle(cx),
            on_quit,
        }
    }

    pub fn with_log_folder(self, log_folder: String) -> Self {
        Self { log_folder, ..self }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if is_plain_tab_key(event) {
            let handles = [self.quit_focus.clone()];
            let _ = cycle_focus_handles(&handles, event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let on_quit = Arc::clone(&self.on_quit);
        window.on_window_should_close(cx, move |_window, cx| {
            remove_window_focus_state(handle, cx);
            on_quit(cx);
            true
        });
        window.set_window_title(texts::APP_DISPLAY_NAME);
        window.focus(&self.quit_focus, cx);
    }

    fn quit_button(
        &self,
        theme: &crate::theme::Theme,
        focus_origin: crate::control_look_rule::FocusOrigin,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let quit_click =
            cx.listener(|this: &mut ErrorDialog, _: &ClickEvent, _window, cx| (this.on_quit)(cx));
        apply_control_look(
            div()
                .id(ERROR_DIALOG_QUIT_ID)
                .debug_selector(|| ERROR_DIALOG_QUIT_ID.to_string())
                .flex_none()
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
            Some(&self.quit_focus),
            ControlLook::button(theme.palette, focus_origin, true),
        )
    }

    fn heading_box(&self, theme: &crate::theme::Theme) -> impl IntoElement {
        labeled_heading_text(
            theme,
            ERROR_DIALOG_HEADING_ID,
            texts::error_heading(self.origin),
        )
        .debug_selector(|| ERROR_DIALOG_HEADING_ID.to_string())
        .flex_none()
        .max_w_full()
    }

    fn message_box(&self, theme: &crate::theme::Theme) -> impl IntoElement {
        // Reserve a minimum height so the cause text never collapses behind a wrapping log path.
        labeled_body_text(
            theme,
            ERROR_DIALOG_MESSAGE_ID,
            prepare_display_text(&self.message),
        )
        .debug_selector(|| ERROR_DIALOG_MESSAGE_ID.to_string())
        .w_full()
        .flex_shrink(ERROR_MESSAGE_SHRINK)
        .min_h(px(ERROR_MESSAGE_MIN_HEIGHT))
        .min_w(px(ZERO_SIZE))
        .overflow_y_scroll()
    }

    fn log_folder_box(&self, theme: &crate::theme::Theme) -> impl IntoElement {
        labeled_body_text(theme, ERROR_DIALOG_LOG_FOLDER_ID, self.log_folder.clone())
            .debug_selector(|| ERROR_DIALOG_LOG_FOLDER_ID.to_string())
            .w_full()
            .flex_shrink(ERROR_LOG_FOLDER_SHRINK)
            .min_h(px(ZERO_SIZE))
            .min_w(px(ZERO_SIZE))
            .max_h(px(ERROR_LOG_FOLDER_MAX_HEIGHT))
            .overflow_y_scroll()
    }
}

impl Render for ErrorDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        sync_focus_origin(window, cx);
        let theme = current_theme(cx);
        let focus_origin = window_focus_origin(window, cx);
        let quit = self.quit_button(&theme, focus_origin, cx);
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(CONTENT_GAP))
            .p(px(ERROR_DIALOG_PADDING))
            .bg(rgb(theme.palette.background))
            // Keep R1 rule 2: clicking free space must not let root_focus steal focus from Quit.
            .on_any_mouse_down(|_event, window, _cx| {
                window.prevent_default();
            })
            .child(self.heading_box(&theme))
            .child(self.message_box(&theme))
            .child(self.log_folder_box(&theme))
            .child(quit);
        let mut root = div()
            .id("error-dialog-root")
            .size_full()
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(ErrorDialog::on_key_down));
        if let Some(family) = crate::theme::text_font_family(cx) {
            root = root.font_family(family);
        }
        with_window_focus_watcher(root).child(body)
    }
}

/// Open the small app error dialog, then quit when the person closes it. Spec 08 B5, E3.
pub fn open_error_window(cx: &mut App, origin: ErrorOrigin, message: String) {
    open_error_window_with_quit(cx, origin, message, default_quit_action());
}

/// Open the error dialog with a caller-supplied quit action. Spec 08 B5, E3.
pub fn open_error_window_with_quit(
    cx: &mut App,
    origin: ErrorOrigin,
    message: String,
    on_quit: QuitAction,
) {
    if !claim_fatal_error(cx) {
        return;
    }
    crate::theme::ensure_app_fonts(cx);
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
        app_id: Some(texts::APP_ID.to_string()),
        ..Default::default()
    };
    let dialog_quit = Arc::clone(&on_quit);
    let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(move |cx| ErrorDialog::with_quit(message, origin, dialog_quit, cx));
        view.update(cx, |dialog, cx| dialog.install(window, cx));
        view
    });
    cx.spawn(async move |cx| {
        if opened.await.is_err() {
            cx.update(|cx| on_quit(cx));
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
