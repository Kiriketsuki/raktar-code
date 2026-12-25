//! Shared controls and main window wiring of the providers page.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, KeyDownEvent, Role,
    ScrollHandle, Stateful, Toggled, Window, div, px, rgb,
};
use raktar_client::{CheckRequestInput, ClientError, ProviderRecord};

use crate::a11y_label::as_accessible_label;
use crate::app_lifecycle::{
    request_check as send_check_request, start_local_agent_settings_update,
};
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::main_window::{MainWindow, heading_text};
use crate::providers_form_model::{ProviderAction, ProvidersEvent};
use crate::providers_form_rows::{RowId, VariableRow};
use crate::providers_texts as texts;
use crate::scroll_bar_view::ScrollBarView;
use crate::settings_controls::render_page_heading;
use crate::settings_model::SettingsPageId;
use crate::settings_reset_model::SettingsProblemBanner;
use crate::settings_reset_texts::{RESET_CONTROL_ARIA_LABEL, RESET_CONTROL_LABEL};
use crate::settings_scroll::{self, PendingRowScroll};
use crate::settings_search_model::SettingEntry;
use crate::settings_texts;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::text_field::TextFieldView;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, PROVIDERS_RECORD_WIDTH,
    SETTINGS_CONTENT_PADDING, TEXT_SIZE_BODY, Theme,
};

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";
pub const PROVIDERS_RESET_BANNER_ID: &str = "providers-settings-reset-banner";
pub const PROVIDERS_RESET_TEXT_ID: &str = "providers-settings-reset-text";
pub const PROVIDERS_RESET_BUTTON_ID: &str = "providers-settings-reset-button";
pub const ROW_ENABLED_ID: &str = "settings-row-providers-enabled";
pub const ROW_DISPLAY_NAME_ID: &str = "settings-row-providers-display-name";
pub const ROW_EXECUTABLE_ID: &str = "settings-row-providers-executable";
pub const ROW_ARGUMENTS_ID: &str = "settings-row-providers-arguments";
pub const ROW_VARIABLES_ID: &str = "settings-row-providers-variables";

pub const ENABLED_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_ENABLED_ID,
    name: texts::ENABLED_LABEL,
    description: texts::ENABLED_DESCRIPTION,
};
pub const DISPLAY_NAME_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_DISPLAY_NAME_ID,
    name: texts::DISPLAY_NAME_LABEL,
    description: texts::DISPLAY_NAME_DESCRIPTION,
};
pub const EXECUTABLE_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_EXECUTABLE_ID,
    name: texts::EXECUTABLE_LABEL,
    description: texts::EXECUTABLE_DESCRIPTION,
};
pub const ARGUMENTS_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_ARGUMENTS_ID,
    name: texts::ARGUMENTS_LABEL,
    description: texts::ARGUMENTS_DESCRIPTION,
};
pub const VARIABLES_ENTRY: SettingEntry = SettingEntry {
    row_id: ROW_VARIABLES_ID,
    name: texts::VARIABLES_LABEL,
    description: texts::VARIABLES_DESCRIPTION,
};

pub const SEARCH_ENTRIES: &[SettingEntry] = &[
    ENABLED_ENTRY,
    DISPLAY_NAME_ENTRY,
    EXECUTABLE_ENTRY,
    ARGUMENTS_ENTRY,
    VARIABLES_ENTRY,
];

pub(crate) struct RowScrollTarget<'a> {
    pub(crate) scroll: &'a ScrollHandle,
    pub(crate) bar: &'a Entity<ScrollBarView>,
    pub(crate) pending: &'a PendingRowScroll,
}

pub(crate) fn providers_scroll_box(scroll: &ScrollHandle, theme: &Theme) -> Stateful<Div> {
    div()
        .id("providers-scroll-content")
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .gap(px(CONTENT_GAP))
        .px(px(SETTINGS_CONTENT_PADDING))
        .py(px(CONTENT_GAP))
        .child(render_page_heading(
            theme,
            settings_texts::PAGE_PROVIDERS_TITLE,
        ))
}

pub(crate) fn render_reset_banner(
    theme: &Theme,
    banner: &SettingsProblemBanner,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut box_view = div()
        .id(PROVIDERS_RESET_BANNER_ID)
        .debug_selector(|| PROVIDERS_RESET_BANNER_ID.to_string())
        .role(Role::Alert)
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .p(px(CONTROL_PADDING_X))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.danger))
        .rounded_sm()
        .child(note_element(
            theme.palette,
            PROVIDERS_RESET_TEXT_ID,
            banner.text.clone(),
            false,
        ));
    if banner.show_reset_control {
        let button = plain_control(
            theme.palette,
            PROVIDERS_RESET_BUTTON_ID.to_string(),
            RESET_CONTROL_LABEL.to_string(),
            RESET_CONTROL_ARIA_LABEL.to_string(),
            true,
            focus,
            origin,
            click,
        );
        box_view = box_view.child(div().flex().justify_start().child(button));
    }
    box_view
}

pub(crate) fn label_element(palette: crate::theme::Palette, text: &'static str) -> Stateful<Div> {
    as_accessible_label(div().id(text), text)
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
    as_accessible_label(div().id(id.into()), text.clone())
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
    as_accessible_label(div().id(id), text.clone())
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
    entry: SettingEntry,
    target: RowScrollTarget<'_>,
    field: Entity<TextFieldView>,
) -> AnyElement {
    let row = setting_row_shell(
        entry,
        target,
        theme.palette,
        label_element(theme.palette, entry.name),
        Some(field.into_any_element()),
    );
    div().min_w(px(0.0)).flex_1().child(row).into_any_element()
}

pub(crate) fn switch_setting_row(
    theme: &Theme,
    entry: SettingEntry,
    target: RowScrollTarget<'_>,
    toggle: impl IntoElement,
) -> AnyElement {
    let line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(label_element(theme.palette, entry.name))
        .child(toggle);
    setting_row_shell(entry, target, theme.palette, line, None)
}

pub(crate) fn section_setting_row(
    theme: &Theme,
    entry: SettingEntry,
    target: RowScrollTarget<'_>,
    body: AnyElement,
) -> AnyElement {
    setting_row_shell(
        entry,
        target,
        theme.palette,
        section_heading(theme, entry.name),
        Some(body),
    )
}

fn description_element(
    palette: crate::theme::Palette,
    row_id: &'static str,
    text: &'static str,
) -> Stateful<Div> {
    as_accessible_label(div().id(format!("settings-description-{row_id}")), text)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.muted_foreground))
        .child(text)
}

fn setting_row_shell(
    entry: SettingEntry,
    target: RowScrollTarget<'_>,
    palette: crate::theme::Palette,
    header: impl IntoElement,
    body: Option<AnyElement>,
) -> AnyElement {
    let row_id = entry.row_id;
    let mut row = div()
        .id(row_id)
        .debug_selector(move || row_id.to_string())
        .relative()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .child(header)
        .child(description_element(palette, row_id, entry.description));
    if let Some(body) = body {
        row = row.child(body);
    }
    row.child(settings_scroll::row_scroll_probe(
        SettingsPageId::Providers,
        row_id,
        target.scroll.clone(),
        target.bar.clone(),
        target.pending.clone(),
    ))
    .into_any_element()
}

pub(crate) fn add_control(
    palette: crate::theme::Palette,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    plain_control(
        palette,
        id.to_string(),
        label.to_string(),
        label.to_string(),
        enabled,
        focus,
        origin,
        click,
    )
}

pub(crate) fn optional_note(
    column: Div,
    palette: crate::theme::Palette,
    id: &'static str,
    note: Option<&str>,
) -> Div {
    match note {
        Some(text) => column.child(note_element(palette, id, text.to_string(), true)),
        None => column,
    }
}

pub(crate) fn variable_row_marks(
    mut column: Div,
    palette: crate::theme::Palette,
    row: &VariableRow,
) -> Div {
    if row.redacted && row.value.is_empty() {
        column = column.child(note_element(
            palette,
            format!("providers-redacted-mark-{}", row.id),
            texts::REDACTED_MARK.to_string(),
            false,
        ));
    }
    if let Some(issue) = row.name_mark {
        column = column.child(note_element(
            palette,
            format!("providers-name-mark-{}", row.id),
            texts::variable_name_mark_text(issue).to_string(),
            true,
        ));
    }
    column
}

pub(crate) fn argument_row_view(
    palette: crate::theme::Palette,
    id: RowId,
    field: Option<Entity<TextFieldView>>,
    editable: bool,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let remove = plain_control(
        palette,
        format!("providers-remove-argument-{id}"),
        texts::REMOVE_LABEL.to_string(),
        texts::REMOVE_ARGUMENT_LABEL.to_string(),
        editable,
        focus,
        origin,
        click,
    );
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .children(field)
        .child(remove)
        .into_any_element()
}

pub(crate) fn providers_header_row(
    palette: crate::theme::Palette,
    button: Stateful<Div>,
    checked_text: String,
) -> AnyElement {
    let time = note_element(palette, "providers-note-check-time", checked_text, false);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(button)
        .child(time)
        .into_any_element()
}

pub(crate) fn providers_body_layout(
    form: AnyElement,
    record: AnyElement,
    stacked: bool,
) -> AnyElement {
    let body = div().flex().gap(px(CONTENT_GAP));
    let body = if stacked {
        body.flex_col()
    } else {
        body.flex_row().items_start()
    };
    body.child(form).child(record).into_any_element()
}

pub(crate) fn variable_controls_line(
    name: Option<Entity<TextFieldView>>,
    value: Option<Entity<TextFieldView>>,
    sensitive: AnyElement,
    remove: Stateful<Div>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .children(name)
        .children(value)
        .child(sensitive)
        .child(remove)
}

pub(crate) fn providers_page_shell(
    page_id: &'static str,
    content: AnyElement,
    bar: Entity<ScrollBarView>,
    on_key: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(page_id)
        .debug_selector(move || page_id.to_string())
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .on_key_down(on_key)
        .child(content)
        .child(bar)
        .into_any_element()
}

pub(crate) fn record_field(theme: &Theme, label: &str, value: &str) -> Stateful<Div> {
    record_line(theme, format!("{label}: {value}"))
}

pub(crate) fn render_provider_record(
    theme: &Theme,
    agent_name: String,
    record: Option<&ProviderRecord>,
    stacked: bool,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .child(section_heading(theme, texts::RECORD_HEADING))
        .child(record_line(theme, agent_name));
    column = if stacked {
        column.w_full()
    } else {
        column.w(px(PROVIDERS_RECORD_WIDTH)).flex_none()
    };
    if let Some(record) = record {
        column = column.child(record_field(
            theme,
            texts::RECORD_STATE_LABEL,
            texts::record_state_text(record),
        ));
        if let Some(msg) = record.message.as_deref().filter(|text| !text.is_empty()) {
            column = column.child(record_field(theme, texts::RECORD_MESSAGE_LABEL, msg));
        }
        if let Some(ver) = record.version.as_deref() {
            column = column.child(record_field(theme, texts::RECORD_VERSION_LABEL, ver));
        }
        column = column.child(record_field(
            theme,
            texts::RECORD_SIGN_IN_LABEL,
            texts::sign_in_text(record.sign_in_status),
        ));
    } else {
        column = column.child(note_element(
            theme.palette,
            "providers-note-record-empty".to_string(),
            texts::RECORD_EMPTY.to_string(),
            false,
        ));
    }
    column.into_any_element()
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
        let connected = connection == raktar_client::ConnectionState::Connected;
        let reset_banner = self.settings_reset_banner(connected);
        page.update(cx, |page, cx| {
            page.sync_from_main(&environment, &threads, connection, cx);
            page.set_reset_banner(reset_banner, cx);
        });
    }

    pub(crate) fn apply_providers_event(&mut self, event: ProvidersEvent, cx: &mut Context<Self>) {
        let page = self.settings_ui.screen.read(cx).providers_page().clone();
        page.update(cx, |page, cx| page.apply_from_main(event, cx));
    }

    fn on_provider_action(
        &mut self,
        action: ProviderAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ProviderAction::Notice(notice) => self.push_notice(notice, cx),
            ProviderAction::RequestSettingsReset => self.request_settings_reset(window, cx),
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
