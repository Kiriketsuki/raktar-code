//! Boot and local connection content views for the main window.

use gpui::{
    App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::boot_view::{BootContent, ConnectionContent, MainContent};
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::texts;
use crate::theme::{
    APP_ICON_FONT_SIZE, APP_ICON_SIZE, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y,
    MAIN_CONTENT_PADDING, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme,
};

const BOOT_REFUSAL_ID: &str = "boot-refusal-message";
const BOOT_STARTING_ID: &str = "boot-starting-text";
const BOOT_MIGRATION_STEP_ID: &str = "boot-migration-step";
const BOOT_MIGRATION_ELAPSED_ID: &str = "boot-migration-elapsed";
const BOOT_STARTUP_NOTICE_ID: &str = "boot-startup-notice";
const CONNECTION_HEADING_ID: &str = "connection-heading";
const CONNECTION_STATE_ID: &str = "connection-state-text";
const CONNECTION_REASON_ID: &str = "connection-failure-reason";
const CONNECTION_NOTE_ID: &str = "connection-note";
const CONNECTION_STARTUP_NOTICE_ID: &str = "connection-startup-notice";

pub(crate) fn main_content_area(child: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .items_center()
        .justify_center()
        .p(px(MAIN_CONTENT_PADDING))
        .child(child)
}

fn body_text(theme: &Theme, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

pub(crate) fn heading_text(theme: &Theme, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(TEXT_SIZE_HEADING))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

pub(crate) fn labeled_body_text(
    theme: &Theme,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let element = body_text(theme, text.clone()).id(id);
    if text.trim().is_empty() {
        element
    } else {
        as_accessible_label(element, text)
    }
}

pub(crate) fn labeled_heading_text(
    theme: &Theme,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let element = heading_text(theme, text.clone()).id(id);
    if text.trim().is_empty() {
        element
    } else {
        as_accessible_label(element, text)
    }
}

pub(crate) fn render_main_content(
    theme: &Theme,
    content: MainContent,
    retry_focus: &FocusHandle,
    origin: FocusOrigin,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    match content {
        MainContent::Boot(content) => render_boot(theme, content),
        MainContent::Connection(content) => {
            render_connection(theme, content, retry_focus, origin, retry_click)
        }
    }
}

fn render_boot(theme: &Theme, content: BootContent) -> Div {
    if !content.show_starting {
        let message = content.startup_notice.map_or("", |notice| notice.message());
        return div()
            .flex()
            .flex_col()
            .items_center()
            .child(labeled_body_text(theme, BOOT_REFUSAL_ID, message));
    }
    let mut boot = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(app_icon(theme))
        .child(labeled_body_text(
            theme,
            BOOT_STARTING_ID,
            texts::BOOT_STARTING_TEXT,
        ));
    if let Some(migration) = content.migration {
        let line = match migration.step {
            Some(step) => texts::migration_step_text(step.step_number, step.step_count),
            None => texts::MIGRATION_STARTED_TEXT.to_string(),
        };
        boot = boot
            .child(labeled_body_text(theme, BOOT_MIGRATION_STEP_ID, line))
            .child(labeled_body_text(
                theme,
                BOOT_MIGRATION_ELAPSED_ID,
                texts::migration_elapsed_text(migration.elapsed),
            ));
    }
    if let Some(notice) = content.startup_notice {
        boot = boot.child(labeled_body_text(
            theme,
            BOOT_STARTUP_NOTICE_ID,
            notice.message(),
        ));
    }
    boot
}

fn render_connection(
    theme: &Theme,
    content: ConnectionContent,
    retry_focus: &FocusHandle,
    origin: FocusOrigin,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let mut panel = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(labeled_heading_text(
            theme,
            CONNECTION_HEADING_ID,
            texts::CONNECTION_HEADING,
        ))
        .child(labeled_body_text(
            theme,
            CONNECTION_STATE_ID,
            texts::connection_state_text(content.state),
        ));
    if let Some(reason) = content.reason {
        panel = panel.child(labeled_body_text(
            theme,
            CONNECTION_REASON_ID,
            texts::failure_reason_text(reason),
        ));
    }
    if let Some(note) = content.note {
        panel = panel.child(labeled_body_text(theme, CONNECTION_NOTE_ID, note));
    }
    if let Some(notice) = content.startup_notice {
        panel = panel.child(labeled_body_text(
            theme,
            CONNECTION_STARTUP_NOTICE_ID,
            notice.message(),
        ));
    }
    if content.retry_visible {
        panel = panel.child(retry_button(theme, retry_focus, origin, retry_click));
    }
    panel
}

fn retry_button(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    apply_control_look(
        div()
            .id("retry-local-connection")
            .debug_selector(|| "retry-local-connection".to_string())
            .role(Role::Button)
            .aria_label(texts::RETRY_ARIA_LABEL)
            .flex()
            .items_center()
            .justify_center()
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_sm()
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .on_click(retry_click)
            .child(texts::RETRY_LABEL),
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}

fn app_icon(theme: &Theme) -> impl IntoElement {
    div()
        .id("app-icon")
        .role(Role::Image)
        .aria_label(texts::APP_ICON_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .size(px(APP_ICON_SIZE))
        .rounded_lg()
        .bg(rgb(theme.palette.accent))
        .child(
            div()
                .text_size(px(APP_ICON_FONT_SIZE))
                .text_color(rgb(theme.palette.panel))
                .child(texts::APP_ICON_MARK),
        )
}
