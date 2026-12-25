//! GPUI views for the home route states of spec 08 B41 to B45 and E16.

use gpui::{
    App, ClickEvent, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, Role,
    Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::error_notice::prepare_display_text;
use crate::main_window_boot::labeled_body_text;
use crate::texts;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

pub const HOME_ADD_CONTROL_ID: &str = "home-add-project";
pub const HOME_RETRY_CONTROL_ID: &str = "home-draft-retry";
pub const HOME_NOTE_ID: &str = "home-note";
const HOME_LOADING_TEXT_ID: &str = "home-loading-text";
const HOME_EMPTY_TEXT_ID: &str = "home-empty-text";
const HOME_DRAFT_ERROR_TEXT_ID: &str = "home-draft-error-text";
const HOME_DRAFT_ERROR_MESSAGE_ID: &str = "home-draft-error-message";

pub type ClickAction = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub struct HomeActions<'a> {
    pub focus: &'a FocusHandle,
    pub focus_origin: FocusOrigin,
    pub add_click: ClickAction,
    pub retry_click: ClickAction,
    pub note: Option<&'static str>,
}

pub fn render_home_content(
    theme: &Theme,
    content: crate::home_route::HomeContent,
    actions: HomeActions<'_>,
) -> Div {
    match content {
        crate::home_route::HomeContent::Loading | crate::home_route::HomeContent::Opening => {
            plain_loading(theme)
        }
        crate::home_route::HomeContent::Empty => render_empty(theme, actions),
        crate::home_route::HomeContent::Error { message } => render_error(theme, &message, actions),
    }
}

fn plain_loading(theme: &Theme) -> Div {
    div().flex().flex_col().items_center().child(body_text(
        theme,
        HOME_LOADING_TEXT_ID,
        texts::ROUTE_LOADING_TEXT,
    ))
}

fn render_empty(theme: &Theme, actions: HomeActions<'_>) -> Div {
    let mut view = column()
        .child(heading_text(theme, texts::HOME_EMPTY_HEADING))
        .child(body_text(theme, HOME_EMPTY_TEXT_ID, texts::HOME_EMPTY_TEXT))
        .child(control_button(
            theme,
            HOME_ADD_CONTROL_ID,
            texts::ADD_PROJECT_LABEL,
            texts::ADD_PROJECT_LABEL,
            actions.focus,
            actions.focus_origin,
            actions.add_click,
        ));
    if let Some(note) = actions.note {
        view = view.child(
            body_text(theme, HOME_NOTE_ID, note).debug_selector(|| HOME_NOTE_ID.to_string()),
        );
    }
    view
}

fn render_error(theme: &Theme, message: &str, actions: HomeActions<'_>) -> Div {
    column()
        .child(heading_text(theme, texts::HOME_DRAFT_ERROR_HEADING))
        .child(body_text(
            theme,
            HOME_DRAFT_ERROR_TEXT_ID,
            texts::HOME_DRAFT_ERROR_TEXT,
        ))
        .child(body_text(
            theme,
            HOME_DRAFT_ERROR_MESSAGE_ID,
            prepare_display_text(message),
        ))
        .child(control_button(
            theme,
            HOME_RETRY_CONTROL_ID,
            texts::RETRY_LABEL,
            texts::HOME_DRAFT_RETRY_ARIA_LABEL,
            actions.focus,
            actions.focus_origin,
            actions.retry_click,
        ))
}

fn column() -> Div {
    div().flex().flex_col().items_center().gap(px(CONTENT_GAP))
}

fn body_text(
    theme: &Theme,
    id: &'static str,
    text: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
    labeled_body_text(theme, id, text)
}

fn heading_text(theme: &Theme, text: impl Into<gpui::SharedString>) -> impl IntoElement {
    let text: gpui::SharedString = text.into();
    div()
        .id(format!("home-heading-{text}"))
        .role(Role::Heading)
        .aria_label(text.clone())
        .text_size(px(crate::theme::TEXT_SIZE_HEADING))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

fn control_button(
    theme: &Theme,
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> impl IntoElement {
    apply_control_look(
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .accessibility_id(id)
            .role(Role::Button)
            .aria_label(aria_label)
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
            .on_click(click)
            .child(label),
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}
