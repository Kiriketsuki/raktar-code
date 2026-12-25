//! GPUI view of the welcome gate of spec 07 B16 to B26, B51, B52 and E13 to E15.

use gpui::{
    AnyElement, App, ClickEvent, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::text_field::TextFieldView;
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme,
};
use crate::welcome_gate_model::{WelcomeGateParts, WelcomeOutput};
use crate::welcome_gate_texts as gate_texts;

pub const WELCOME_GATE_ID: &str = "welcome-gate";
pub const WELCOME_COLUMN_ID: &str = "welcome-gate-column";
pub const WELCOME_HEADLINE_ID: &str = "welcome-gate-headline";
pub const WELCOME_AGENT_ROW_ID: &str = "welcome-agent-row";
pub const WELCOME_AGENT_NAME_ID: &str = "welcome-agent-name";
pub const WELCOME_AGENT_CHECKING_ID: &str = "welcome-agent-checking";
pub const WELCOME_AGENT_STATUS_ID: &str = "welcome-agent-status";
pub const WELCOME_AGENT_MESSAGE_ID: &str = "welcome-agent-message";
pub const WELCOME_AGENT_VERSION_ID: &str = "welcome-agent-version";
pub const WELCOME_AGENT_SIGN_IN_ID: &str = "welcome-agent-sign-in";
pub const WELCOME_OPEN_PROVIDERS_ID: &str = "welcome-open-providers";
pub const WELCOME_START_ACTIONS_ID: &str = "welcome-start-actions";
pub const WELCOME_START_WITHOUT_AGENT_ID: &str = "welcome-start-without-agent";
pub const WELCOME_START_PRIMARY_ID: &str = "welcome-start-primary";
pub const WELCOME_RECOVERY_ID: &str = "welcome-recovery";
pub const WELCOME_RECOVERY_COLUMN_ID: &str = "welcome-recovery-column";
pub const WELCOME_RETRY_ID: &str = "welcome-recovery-retry";
pub const WELCOME_SETTINGS_PATH_ID: &str = "welcome-settings-path";
pub const WELCOME_RELOAD_ID: &str = "welcome-recovery-reload";
pub const WELCOME_PENDING_ID: &str = "welcome-pending";

pub const WELCOME_COLUMN_MAX_WIDTH: f32 = 560.0;

pub type WelcomeClickAction = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub struct WelcomeViewInputs<'a> {
    pub focus_origin: FocusOrigin,
    pub open_providers_focus: &'a FocusHandle,
    pub start_without_agent_focus: &'a FocusHandle,
    pub start_primary_focus: &'a FocusHandle,
    pub retry_focus: &'a FocusHandle,
    pub reload_focus: &'a FocusHandle,
    pub scroll: &'a ScrollHandle,
    pub scroll_bar: &'a Entity<ScrollBarView>,
    pub settings_path: &'a str,
    pub settings_path_field: Option<Entity<TextFieldView>>,
    pub open_providers_click: WelcomeClickAction,
    pub start_without_agent_click: WelcomeClickAction,
    pub start_primary_click: WelcomeClickAction,
    pub retry_click: WelcomeClickAction,
    pub reload_click: WelcomeClickAction,
}

pub fn render_welcome_output(
    theme: &Theme,
    output: &WelcomeOutput,
    input: WelcomeViewInputs<'_>,
) -> AnyElement {
    match output {
        WelcomeOutput::Pending => render_pending(theme),
        WelcomeOutput::Gate(parts) => render_gate(theme, parts, input),
        WelcomeOutput::RecoveryRetry { retry_enabled } => render_settings_recovery(
            theme,
            input.focus_origin,
            *retry_enabled,
            input.settings_path,
            input.settings_path_field,
            input.retry_focus,
            input.retry_click,
        ),
        WelcomeOutput::RecoveryReload => render_recovery(
            theme,
            input.focus_origin,
            gate_texts::CONNECTION_RECOVERY_HEADING,
            gate_texts::CONNECTION_RECOVERY_TEXT,
            WELCOME_RELOAD_ID,
            gate_texts::RELOAD_LABEL,
            gate_texts::RELOAD_ARIA_LABEL,
            true,
            input.reload_focus,
            input.reload_click,
        ),
        WelcomeOutput::Skipped => div().into_any_element(),
    }
}

fn render_pending(theme: &Theme) -> AnyElement {
    div()
        .id(WELCOME_PENDING_ID)
        .debug_selector(|| WELCOME_PENDING_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .child(body_text(theme, texts::ROUTE_LOADING_TEXT))
        .into_any_element()
}

fn render_gate(
    theme: &Theme,
    parts: &WelcomeGateParts,
    input: WelcomeViewInputs<'_>,
) -> AnyElement {
    let scroll_bar = input.scroll_bar.clone();
    let column = gate_column(theme, parts, input);
    div()
        .id(WELCOME_GATE_ID)
        .debug_selector(|| WELCOME_GATE_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .min_h(px(0.0))
        .items_center()
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .max_w(px(WELCOME_COLUMN_MAX_WIDTH))
                .child(column)
                .child(scroll_bar),
        )
        .into_any_element()
}

fn gate_column(
    theme: &Theme,
    parts: &WelcomeGateParts,
    input: WelcomeViewInputs<'_>,
) -> AnyElement {
    let source = ScrollSource::Handle(input.scroll.clone());
    let on_key = gate_scroll_handler(source, input.scroll_bar.clone());
    div()
        .id(WELCOME_COLUMN_ID)
        .debug_selector(|| WELCOME_COLUMN_ID.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .pr(px(CONTENT_GAP))
        .gap(px(CONTENT_GAP))
        .overflow_y_scroll()
        .track_scroll(input.scroll)
        .on_key_down(on_key)
        .child(heading_text(
            theme,
            WELCOME_HEADLINE_ID,
            gate_texts::HEADLINE,
        ))
        .child(render_agent_row(
            theme,
            input.focus_origin,
            parts,
            input.open_providers_focus,
            input.open_providers_click,
        ))
        .child(render_start_actions(
            theme,
            input.focus_origin,
            parts,
            input.start_without_agent_focus,
            input.start_primary_focus,
            input.start_without_agent_click,
            input.start_primary_click,
        ))
        .into_any_element()
}

fn gate_scroll_handler(
    source: ScrollSource,
    bar: Entity<ScrollBarView>,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if handle_scroll_key(&source, &bar, event, window, cx) {
            cx.stop_propagation();
        }
    }
}

fn render_agent_row(
    theme: &Theme,
    origin: FocusOrigin,
    parts: &WelcomeGateParts,
    open_focus: &FocusHandle,
    open_click: WelcomeClickAction,
) -> AnyElement {
    let mut row = agent_row_shell(theme, parts).children(agent_field_views(theme, parts));
    if parts.open_providers_visible {
        row = row.child(control_button(
            theme,
            origin,
            WELCOME_OPEN_PROVIDERS_ID,
            gate_texts::OPEN_PROVIDERS_LABEL,
            gate_texts::OPEN_PROVIDERS_ARIA_LABEL,
            true,
            Some(open_focus),
            Some(open_click),
        ));
    }
    row.into_any_element()
}

fn agent_row_shell(theme: &Theme, parts: &WelcomeGateParts) -> Stateful<Div> {
    div()
        .id(WELCOME_AGENT_ROW_ID)
        .debug_selector(|| WELCOME_AGENT_ROW_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .gap(px(CONTENT_GAP))
        .child(heading_text(
            theme,
            WELCOME_AGENT_ROW_ID,
            gate_texts::AGENT_HEADING,
        ))
        .child(labeled_text(
            theme,
            WELCOME_AGENT_NAME_ID,
            parts.agent_name.clone(),
        ))
}

fn agent_field_views(theme: &Theme, parts: &WelcomeGateParts) -> Vec<AnyElement> {
    let mut fields = Vec::new();
    if parts.checking_note_visible {
        fields.push(labeled_text(
            theme,
            WELCOME_AGENT_CHECKING_ID,
            gate_texts::CHECKING_NOTE,
        ));
    }
    fields.push(labeled_text(
        theme,
        WELCOME_AGENT_STATUS_ID,
        gate_texts::labeled_field(
            gate_texts::STATUS_LABEL,
            gate_texts::agent_status_text(parts.agent_status),
        ),
    ));
    fields.push(labeled_text(
        theme,
        WELCOME_AGENT_SIGN_IN_ID,
        gate_texts::labeled_field(
            gate_texts::SIGN_IN_LABEL,
            gate_texts::sign_in_status_text(parts.sign_in_status),
        ),
    ));
    if let Some(message) = parts.message.as_ref() {
        fields.push(labeled_text(
            theme,
            WELCOME_AGENT_MESSAGE_ID,
            gate_texts::labeled_field(gate_texts::MESSAGE_LABEL, message),
        ));
    }
    if let Some(version) = parts.version.as_ref() {
        fields.push(labeled_text(
            theme,
            WELCOME_AGENT_VERSION_ID,
            gate_texts::labeled_field(gate_texts::VERSION_LABEL, version),
        ));
    }
    fields
}

fn render_start_actions(
    theme: &Theme,
    origin: FocusOrigin,
    parts: &WelcomeGateParts,
    without_agent_focus: &FocusHandle,
    primary_focus: &FocusHandle,
    without_agent_click: WelcomeClickAction,
    primary_click: WelcomeClickAction,
) -> AnyElement {
    let mut actions = div()
        .id(WELCOME_START_ACTIONS_ID)
        .debug_selector(|| WELCOME_START_ACTIONS_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .gap(px(CONTENT_GAP));
    if parts.start_without_agent_visible {
        actions = actions.child(control_button(
            theme,
            origin,
            WELCOME_START_WITHOUT_AGENT_ID,
            gate_texts::START_WITHOUT_AGENT_LABEL,
            gate_texts::START_WITHOUT_AGENT_ARIA_LABEL,
            true,
            Some(without_agent_focus),
            Some(without_agent_click),
        ));
    }
    let primary_focus = parts.primary_enabled.then_some(primary_focus);
    let primary_click = parts.primary_enabled.then_some(primary_click);
    actions
        .child(control_button(
            theme,
            origin,
            WELCOME_START_PRIMARY_ID,
            gate_texts::START_PRIMARY_LABEL,
            gate_texts::START_PRIMARY_ARIA_LABEL,
            parts.primary_enabled,
            primary_focus,
            primary_click,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_settings_recovery(
    theme: &Theme,
    origin: FocusOrigin,
    retry_enabled: bool,
    settings_path: &str,
    settings_path_field: Option<Entity<TextFieldView>>,
    focus: &FocusHandle,
    click: WelcomeClickAction,
) -> AnyElement {
    let focus = retry_enabled.then_some(focus);
    let click = retry_enabled.then_some(click);
    recovery_root()
        .child(
            recovery_column()
                .child(heading_text(
                    theme,
                    WELCOME_RECOVERY_ID,
                    gate_texts::SETTINGS_RECOVERY_HEADING,
                ))
                .child(body_text(theme, gate_texts::settings_recovery_text(settings_path)).w_full())
                .child(render_path_field(theme, settings_path, settings_path_field))
                .child(control_button(
                    theme,
                    origin,
                    WELCOME_RETRY_ID,
                    gate_texts::RETRY_LABEL,
                    gate_texts::RETRY_ARIA_LABEL,
                    retry_enabled,
                    focus,
                    click,
                )),
        )
        .into_any_element()
}

fn render_path_field(
    theme: &Theme,
    settings_path: &str,
    field: Option<Entity<TextFieldView>>,
) -> AnyElement {
    let wrapper = div()
        .id(WELCOME_SETTINGS_PATH_ID)
        .debug_selector(|| WELCOME_SETTINGS_PATH_ID.to_string())
        .w_full();
    match field {
        Some(field) => wrapper.child(field).into_any_element(),
        None => wrapper
            .child(body_text(theme, settings_path.to_string()))
            .into_any_element(),
    }
}

fn recovery_root() -> Stateful<Div> {
    div()
        .id(WELCOME_RECOVERY_ID)
        .debug_selector(|| WELCOME_RECOVERY_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
}

fn recovery_column() -> Stateful<Div> {
    div()
        .id(WELCOME_RECOVERY_COLUMN_ID)
        .debug_selector(|| WELCOME_RECOVERY_COLUMN_ID.to_string())
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(WELCOME_COLUMN_MAX_WIDTH))
        .items_center()
        .gap(px(CONTENT_GAP))
}

#[allow(clippy::too_many_arguments)]
fn render_recovery(
    theme: &Theme,
    origin: FocusOrigin,
    heading: &'static str,
    text: &'static str,
    button_id: &'static str,
    button_label: &'static str,
    button_aria_label: &'static str,
    button_enabled: bool,
    focus: &FocusHandle,
    click: WelcomeClickAction,
) -> AnyElement {
    let focus = button_enabled.then_some(focus);
    let click = button_enabled.then_some(click);
    recovery_root()
        .child(
            recovery_column()
                .child(heading_text(theme, WELCOME_RECOVERY_ID, heading))
                .child(body_text(theme, text).w_full())
                .child(control_button(
                    theme,
                    origin,
                    button_id,
                    button_label,
                    button_aria_label,
                    button_enabled,
                    focus,
                    click,
                )),
        )
        .into_any_element()
}

fn heading_text(theme: &Theme, id: &'static str, text: &'static str) -> AnyElement {
    let label: SharedString = text.into();
    div()
        .id(format!("{id}-heading"))
        .debug_selector(move || format!("{id}-heading"))
        .role(Role::Heading)
        .aria_label(label.clone())
        .text_size(px(TEXT_SIZE_HEADING))
        .text_color(rgb(theme.palette.foreground))
        .child(label)
        .into_any_element()
}

fn body_text(theme: &Theme, text: impl Into<SharedString>) -> Stateful<Div> {
    let text: SharedString = text.into();
    let id = format!("welcome-body-{text}");
    as_accessible_label(div().id(id), text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

fn labeled_text(theme: &Theme, id: &'static str, text: impl Into<SharedString>) -> AnyElement {
    let text: SharedString = text.into();
    as_accessible_label(
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .accessibility_id(id),
        text.clone(),
    )
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(theme.palette.foreground))
    .child(text)
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    theme: &Theme,
    origin: FocusOrigin,
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    enabled: bool,
    focus: Option<&FocusHandle>,
    click: Option<WelcomeClickAction>,
) -> Stateful<Div> {
    let mut button = div()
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
        .text_color(rgb(theme.palette.foreground));
    if enabled && let Some(click) = click {
        button = button.on_click(click);
    }
    let focus = enabled.then_some(focus).flatten();
    apply_control_look(
        button,
        focus,
        ControlLook::button(theme.palette, origin, enabled),
    )
    .child(label)
}
