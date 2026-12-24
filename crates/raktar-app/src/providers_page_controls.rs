//! Shared controls and main window wiring of the providers page.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Context, Div, Entity, FocusHandle, Role, Stateful, Toggled, Window, div, px,
    rgb,
};
use raktar_client::{CheckRequestInput, ClientError};

use crate::app_lifecycle::{
    request_check as send_check_request, start_local_agent_settings_update,
};
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::main_window::{MainWindow, heading_text};
use crate::providers_form_model::{ProviderAction, ProvidersEvent};
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::text_field::TextFieldView;
use crate::theme::{CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, Theme};

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

pub(crate) fn label_element(palette: crate::theme::Palette, text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Label)
        .aria_label(text)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(text)
}

pub(crate) fn note_element(
    palette: crate::theme::Palette,
    id: impl Into<String>,
    text: String,
    error: bool,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .role(Role::Label)
        .aria_label(text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(if error {
            palette.danger
        } else {
            palette.muted_foreground
        }))
        .child(text)
}

pub(crate) fn record_line(theme: &Theme, text: String) -> Stateful<Div> {
    let id = format!("providers-record-{text}");
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

pub(crate) fn section_heading(theme: &Theme, title: &'static str) -> Stateful<Div> {
    div()
        .id(title)
        .role(Role::Heading)
        .aria_label(title)
        .child(heading_text(theme, title))
}

pub(crate) fn labeled_field(
    theme: &Theme,
    label: &'static str,
    field: Entity<TextFieldView>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .child(label_element(theme.palette, label))
        .child(field)
}

pub(crate) fn record_field(theme: &Theme, label: &str, value: &str) -> Stateful<Div> {
    record_line(theme, format!("{label}: {value}"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn plain_control(
    palette: crate::theme::Palette,
    id: String,
    label: String,
    aria_label: String,
    enabled: bool,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let debug = id.clone();
    let button = div()
        .id(id)
        .debug_selector(move || debug.clone())
        .role(Role::Button)
        .aria_label(aria_label)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground));
    finish_control(button, palette, origin, enabled, focus, label, click)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn toggle_control(
    palette: crate::theme::Palette,
    id: String,
    label: String,
    aria_label: String,
    checked: bool,
    role: Role,
    enabled: bool,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let debug = id.clone();
    let border = if checked {
        palette.accent
    } else {
        palette.border
    };
    let button = div()
        .id(id)
        .debug_selector(move || debug.clone())
        .role(role)
        .aria_label(aria_label)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground));
    finish_control(button, palette, origin, enabled, focus, label, click)
}

fn finish_control(
    mut button: Stateful<Div>,
    palette: crate::theme::Palette,
    origin: FocusOrigin,
    enabled: bool,
    focus: &FocusHandle,
    label: String,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let handle = if enabled {
        button = button.on_click(click);
        Some(focus)
    } else {
        button = button.aria_description(DISABLED_DESCRIPTION.to_string());
        None
    };
    apply_control_look(
        button.child(label),
        handle,
        ControlLook::button(palette, origin, enabled),
    )
}

impl MainWindow {
    pub(crate) fn install_providers_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.settings_ui.screen.read(cx).providers_page().clone();
        let subscription = cx.subscribe_in(
            &page,
            window,
            |this, _page, event: &ProviderAction, window, cx| {
                this.on_provider_action(event.clone(), window, cx);
            },
        );
        self._subscriptions.push(subscription);
    }

    pub(crate) fn sync_providers_page(&mut self, cx: &mut Context<Self>) {
        let page = self.settings_ui.screen.read(cx).providers_page().clone();
        let environment = self.environment.clone();
        let threads = Arc::clone(&self.view.catalog().threads);
        let connection = self.state.connection.state;
        page.update(cx, |page, cx| {
            page.sync_from_main(&environment, &threads, connection, cx);
        });
    }

    pub(crate) fn apply_providers_event(&mut self, event: ProvidersEvent, cx: &mut Context<Self>) {
        let page = self.settings_ui.screen.read(cx).providers_page().clone();
        page.update(cx, |page, cx| page.apply_from_main(event, cx));
    }

    fn on_provider_action(
        &mut self,
        action: ProviderAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ProviderAction::Notice(notice) => self.push_notice(notice, cx),
            ProviderAction::Save(request) => {
                let command_id = request.command_id.clone();
                if !start_local_agent_settings_update(cx, request.command_id, request.input) {
                    self.apply_providers_event(
                        ProvidersEvent::SaveReply {
                            command_id,
                            result: Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                        },
                        cx,
                    );
                }
            }
            ProviderAction::Check(request) => {
                let command_id = request.command_id.clone();
                let input = CheckRequestInput {
                    provider_id: Some(request.provider_id),
                };
                if !send_check_request(cx, request.command_id, input) {
                    self.apply_providers_event(
                        ProvidersEvent::CheckReply {
                            command_id,
                            result: Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                        },
                        cx,
                    );
                }
            }
        }
    }
}
