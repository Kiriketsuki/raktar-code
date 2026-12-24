//! GPUI chooser, list and composer row of spec 10 B6 to B9, B78 to B80 and B91.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent, ParentElement, Render, Role,
    ScrollHandle, Stateful, StatefulInteractiveElement, Styled, Window, div, point, px, rgb,
};

use crate::chooser_keys::{
    ChooserAction, ChooserKey, ChooserOpenState, OpenPanel, chooser_key_action,
};
use crate::chooser_model::{ChooserViewModel, ModelRow, ProviderLine};
use crate::chooser_texts;
use crate::composer_row_layout::ComposerRowLayout;
use crate::home_view::ClickAction;
use crate::mode_view;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::permission_mode_view::ModeRow;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::stop_host::StopButtonInput;
use crate::theme::{
    CHOOSER_LIST_MAX_HEIGHT, CHOOSER_LIST_MIN_HEIGHT, COMPOSER_ROW_GAP, COMPOSER_ROW_HEIGHT,
    COMPOSER_ROW_PADDING_X, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, PANEL_WIDTH,
    TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
};

const CHOOSER_PART_ID: &str = "composer-chooser-list";
const LIST_HEADER_PADDING_Y: f32 = 6.0;
const LIST_ROW_PADDING_Y: f32 = 4.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChooserEvent {
    ModelChosen {
        provider_id: String,
        model_id: String,
    },
    ModeChosen(raktar_client::PermissionMode),
}

pub(crate) struct PopupData {
    pub models: Vec<ModelRow>,
    pub modes: Vec<ModeRow>,
    pub provider_line: Option<ProviderLine>,
    pub mode_label: String,
    pub mode_changing: bool,
    pub mode_known: bool,
}

pub(crate) struct PopupContent {
    pub data: PopupData,
    pub return_focus: FocusHandle,
}

pub struct ChooserPopupView {
    model_rows: Vec<ModelRow>,
    mode_rows: Vec<ModeRow>,
    open: ChooserOpenState,
    provider_line: Option<ProviderLine>,
    mode_label: Option<String>,
    mode_changing: bool,
    mode_known: bool,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    open_parts: Entity<OpenPartsState>,
    return_focus: Option<FocusHandle>,
}

impl EventEmitter<ChooserEvent> for ChooserPopupView {}

impl ChooserPopupView {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        Self {
            model_rows: Vec::new(),
            mode_rows: Vec::new(),
            open: ChooserOpenState::closed(),
            provider_line: None,
            mode_label: None,
            mode_changing: false,
            mode_known: false,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle().tab_stop(true),
            open_parts,
            return_focus: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.panel != OpenPanel::None
    }

    pub(crate) fn open_models(
        &mut self,
        content: PopupContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model_rows = content.data.models;
        self.mode_rows = content.data.modes;
        self.provider_line = content.data.provider_line;
        self.mode_label = Some(content.data.mode_label);
        self.mode_changing = content.data.mode_changing;
        self.mode_known = content.data.mode_known;
        self.return_focus = Some(content.return_focus);
        self.open = ChooserOpenState::open_models(&self.model_rows);
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        self.register_part(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn open_modes(
        &mut self,
        content: PopupContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model_rows = content.data.models;
        self.mode_rows = content.data.modes;
        self.provider_line = content.data.provider_line;
        self.mode_label = Some(content.data.mode_label);
        self.mode_changing = content.data.mode_changing;
        self.mode_known = content.data.mode_known;
        self.return_focus = Some(content.return_focus);
        self.open = ChooserOpenState::open_modes(&self.mode_rows);
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        self.register_part(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn refresh(&mut self, data: PopupData, cx: &mut Context<Self>) {
        self.model_rows = data.models;
        self.mode_rows = data.modes;
        self.provider_line = data.provider_line;
        self.mode_label = Some(data.mode_label);
        self.mode_changing = data.mode_changing;
        self.mode_known = data.mode_known;
        self.open = self
            .open
            .clone()
            .reconcile(&self.model_rows, &self.mode_rows);
        cx.notify();
    }

    pub(crate) fn close_on_route_change(&mut self, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        self.open_parts
            .update(cx, |state, _| state.close(CHOOSER_PART_ID));
        self.open = ChooserOpenState::closed();
        cx.notify();
    }

    fn show_modes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode_rows.is_empty() {
            return;
        }
        self.open = ChooserOpenState::open_modes(&self.mode_rows);
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn register_part(&self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let _ = weak.update(cx, |view, cx| view.close_from_state(window, cx));
        });
        self.open_parts.update(cx, |state, _| {
            state.open(CHOOSER_PART_ID.to_string(), handler)
        });
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>, focus: bool) {
        self.open = ChooserOpenState::closed();
        if focus && let Some(handle) = self.return_focus.clone() {
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() {
            self.finish_close(window, cx, true);
        }
    }

    fn close_by_user(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        self.open_parts
            .update(cx, |state, _| state.close(CHOOSER_PART_ID));
        self.finish_close(window, cx, true);
    }

    fn choose_model(
        &mut self,
        provider_id: String,
        model_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_by_user(window, cx);
        cx.emit(ChooserEvent::ModelChosen {
            provider_id,
            model_id,
        });
    }

    fn choose_mode(
        &mut self,
        mode: raktar_client::PermissionMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_by_user(window, cx);
        cx.emit(ChooserEvent::ModeChosen(mode));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() == "escape" {
            let parts = self.open_parts.clone();
            if handle_escape_key(&parts, event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Some(key) = key_from_text(event.keystroke.key.as_str()) else {
            return;
        };
        let (next, action) = chooser_key_action(&self.open, &self.model_rows, &self.mode_rows, key);
        self.open = next;
        match action {
            ChooserAction::None => {}
            ChooserAction::Highlighted(_) => {
                cx.notify();
                cx.stop_propagation();
            }
            ChooserAction::ChooseModel {
                provider_id,
                model_id,
            } => {
                cx.stop_propagation();
                self.choose_model(provider_id, model_id, window, cx);
            }
            ChooserAction::ChooseMode(mode) => {
                cx.stop_propagation();
                self.choose_mode(mode, window, cx);
            }
        }
    }

    fn panel_children(&mut self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut children = Vec::new();
        if self.open.panel == OpenPanel::Models {
            if let Some(line) = self.provider_line.clone() {
                let mut mode_text = self
                    .mode_label
                    .clone()
                    .unwrap_or_else(|| chooser_texts::PERMISSION_MODE_LABEL.to_string());
                if self.mode_changing {
                    mode_text.push_str(chooser_texts::MODE_CHANGING_LABEL);
                }
                let mut mode_control =
                    mode_view::mode_header_control(theme, &mode_text, self.mode_known);
                if self.mode_known {
                    mode_control =
                        mode_control.on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.show_modes(window, cx);
                        }));
                }
                children.push(model_header(theme, &line, mode_control).into_any_element());
            }
            render_model_rows(theme, self, cx, &mut children);
        } else {
            render_mode_rows(theme, self, cx, &mut children);
        }
        children
    }
}

fn key_from_text(key: &str) -> Option<ChooserKey> {
    match key {
        "up" => Some(ChooserKey::Up),
        "down" => Some(ChooserKey::Down),
        "home" => Some(ChooserKey::Home),
        "end" => Some(ChooserKey::End),
        "enter" => Some(ChooserKey::Enter),
        "space" | " " => Some(ChooserKey::Space),
        _ => Some(ChooserKey::Other),
    }
}

fn panel_ids(panel: OpenPanel) -> (&'static str, &'static str) {
    match panel {
        OpenPanel::Modes => (
            chooser_texts::MODE_LIST_ID,
            chooser_texts::PERMISSION_MODE_LABEL,
        ),
        _ => (chooser_texts::CHOOSER_LIST_ID, chooser_texts::CHOOSER_LABEL),
    }
}

fn list_max_height(window: &Window) -> f32 {
    let viewport = window.viewport_size().height.as_f32();
    (viewport - TOP_BAR_HEIGHT - COMPOSER_ROW_HEIGHT - 4.0 * CONTENT_GAP)
        .clamp(CHOOSER_LIST_MIN_HEIGHT, CHOOSER_LIST_MAX_HEIGHT)
}

fn model_row_element(theme: &Theme, row: &ModelRow, active: bool) -> Stateful<Div> {
    let id = row.element_id.clone();
    let mut element = div()
        .id(id.clone())
        .debug_selector(move || id.clone())
        .role(Role::ListBoxOption)
        .aria_label(row.aria_label.clone())
        .aria_selected(row.selected)
        .flex()
        .flex_none()
        .flex_col()
        .justify_center()
        .min_h(px(COMPOSER_ROW_HEIGHT))
        .px(px(CONTROL_PADDING_X))
        .py(px(LIST_ROW_PADDING_Y))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(if row.enabled {
            theme.palette.foreground
        } else {
            theme.palette.muted_foreground
        }))
        .when(active || row.selected, |element| {
            element.bg(rgb(theme.palette.sidebar))
        })
        .child(row.name.clone());
    if let Some(reason) = &row.reason {
        element = element.child(
            div()
                .text_color(rgb(theme.palette.muted_foreground))
                .child(reason.clone()),
        );
    }
    element
}

fn render_model_rows(
    theme: &Theme,
    view: &mut ChooserPopupView,
    cx: &mut Context<ChooserPopupView>,
    children: &mut Vec<AnyElement>,
) {
    let rows = view.model_rows.clone();
    let active = view.open.highlighted_id.clone();
    for row in rows {
        let mut element = model_row_element(
            theme,
            &row,
            active.as_deref() == Some(row.model_id.as_str()),
        );
        if row.enabled {
            let provider_id = row.provider_id.clone();
            let model_id = row.model_id.clone();
            element = element.on_click(cx.listener(
                move |this: &mut ChooserPopupView, _: &ClickEvent, window, cx| {
                    this.choose_model(provider_id.clone(), model_id.clone(), window, cx);
                },
            ));
        } else {
            element = element.aria_description(
                row.reason
                    .clone()
                    .unwrap_or_else(|| DISABLED_DESCRIPTION.to_string()),
            );
        }
        children.push(element.into_any_element());
    }
    if view.model_rows.is_empty() {
        children.push(
            div()
                .px(px(CONTROL_PADDING_X))
                .py(px(CONTROL_PADDING_Y))
                .text_color(rgb(theme.palette.muted_foreground))
                .child(chooser_texts::MODEL_NO_PROVIDER_REASON)
                .into_any_element(),
        );
    }
}

fn render_mode_rows(
    theme: &Theme,
    view: &mut ChooserPopupView,
    cx: &mut Context<ChooserPopupView>,
    children: &mut Vec<AnyElement>,
) {
    let rows = view.mode_rows.clone();
    let active = view.open.highlighted_id.clone();
    for row in rows {
        let mut element =
            mode_view::mode_row(theme, &row, active.as_deref() == Some(row.mode.as_str()));
        if row.enabled {
            let mode = row.mode;
            element = element.on_click(cx.listener(
                move |this: &mut ChooserPopupView, _: &ClickEvent, window, cx| {
                    this.choose_mode(mode, window, cx);
                },
            ));
        }
        children.push(element.into_any_element());
    }
}

fn model_header(
    theme: &Theme,
    provider_line: &ProviderLine,
    mode_control: impl IntoElement,
) -> Div {
    let mut header = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(CONTROL_PADDING_X))
        .px(px(CONTROL_PADDING_X))
        .py(px(LIST_HEADER_PADDING_Y))
        .border_b_1()
        .border_color(rgb(theme.palette.border));
    if provider_line.provider_id.is_some() {
        let label = match provider_line.status_words {
            Some(status) => format!("{}: {status}", provider_line.name),
            None => provider_line.name.clone(),
        };
        let mut name = div()
            .id("chooser-provider-line")
            .role(Role::Label)
            .flex()
            .flex_col()
            .min_w(px(0.0))
            .aria_label(label)
            .child(provider_line.name.clone());
        if let Some(status) = provider_line.status_words {
            name = name.child(
                div()
                    .text_size(px(TEXT_SIZE_BODY))
                    .text_color(rgb(theme.palette.muted_foreground))
                    .child(status),
            );
        }
        header = header.child(name);
    }
    header.child(mode_control)
}

impl Render for ChooserPopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let theme = crate::main_window::current_theme(cx);
        let (id, label) = panel_ids(self.open.panel);
        let children = self.panel_children(&theme, cx);
        div()
            .id(id)
            .debug_selector(|| id.to_string())
            .accessibility_id(id)
            .role(Role::ListBox)
            .aria_label(label)
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_key(event, window, cx)
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                if this.is_open() {
                    this.close_by_user(window, cx);
                    cx.stop_propagation();
                }
            }))
            .absolute()
            .right(px(0.0))
            .bottom(px(COMPOSER_ROW_HEIGHT + COMPOSER_ROW_GAP))
            .w(px(PANEL_WIDTH))
            .max_h(px(list_max_height(window)))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_md()
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .children(children)
            .into_any_element()
    }
}

pub(crate) struct ComposerRowTargets {
    pub chooser_focus: FocusHandle,
    pub mode_focus: FocusHandle,
    pub send_focus: FocusHandle,
    pub chooser_click: ClickAction,
    pub mode_click: ClickAction,
    pub settings_click: ClickAction,
    pub send_click: ClickAction,
    pub stop: Option<StopButtonInput>,
    pub stop_click: Option<ClickAction>,
}

fn chooser_label(view: &ChooserViewModel) -> String {
    let line = &view.provider_line;
    if line.provider_id.is_none() {
        return chooser_texts::CHOOSER_LABEL.to_string();
    }
    let model = view
        .model_rows
        .iter()
        .find(|row| row.selected)
        .map(|row| row.name.as_str());
    match model {
        Some(name) => format!("{}: {}", line.name, name),
        None => line.name.clone(),
    }
}

fn chooser_button(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    click: ClickAction,
) -> Stateful<Div> {
    let label = chooser_label(view);
    let enabled = view.provider_line.provider_id.is_some();
    let mut button = div()
        .id(chooser_texts::CHOOSER_CONTROL_ID)
        .debug_selector(|| chooser_texts::CHOOSER_CONTROL_ID.to_string())
        .accessibility_id(chooser_texts::CHOOSER_CONTROL_ID)
        .role(Role::Button)
        .aria_label(format!("{}{}", chooser_texts::CHOOSER_ARIA_PREFIX, label))
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .overflow_hidden();
    if enabled {
        button = button
            .track_focus(focus)
            .tab_stop(true)
            .text_color(rgb(theme.palette.foreground))
            .on_click(
                move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    click(event, window, cx)
                },
            )
            .child(div().w_full().truncate().child(label));
    } else {
        button = button
            .aria_description(DISABLED_DESCRIPTION)
            .text_color(rgb(theme.palette.muted_foreground))
            .child(label);
    }
    button
}

fn settings_button(
    theme: &Theme,
    width: f32,
    focus: &FocusHandle,
    click: ClickAction,
) -> Stateful<Div> {
    div()
        .id(chooser_texts::CHOOSER_SETTINGS_ID)
        .debug_selector(|| chooser_texts::CHOOSER_SETTINGS_ID.to_string())
        .role(Role::Button)
        .aria_label(chooser_texts::AGENT_NOTICE_SETTINGS_LABEL)
        .track_focus(focus)
        .tab_stop(true)
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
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
        .overflow_hidden()
        .on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| click(event, window, cx),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .child(chooser_texts::AGENT_NOTICE_SETTINGS_LABEL),
        )
}

fn send_button(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    click: ClickAction,
) -> Stateful<Div> {
    let mut button = div()
        .id("composer-send")
        .debug_selector(|| "composer-send".to_string())
        .accessibility_id("composer-send")
        .role(Role::Button)
        .aria_label(crate::composer_texts::SEND_ARIA_LABEL)
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY));
    if view.send.enabled {
        button = button
            .track_focus(focus)
            .tab_stop(true)
            .text_color(rgb(theme.palette.foreground))
            .on_click(
                move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    click(event, window, cx)
                },
            );
    } else {
        if let Some(reason) = view.send.reason_text.clone() {
            button = button.aria_description(reason);
        }
        button = button.text_color(rgb(theme.palette.muted_foreground));
    }
    button.child(crate::composer_texts::SEND_LABEL)
}

pub(crate) fn render_composer_row(
    theme: &Theme,
    view: &ChooserViewModel,
    layout: ComposerRowLayout,
    mode_changing: bool,
    popup: Entity<ChooserPopupView>,
    targets: ComposerRowTargets,
) -> Div {
    let ComposerRowTargets {
        chooser_focus,
        mode_focus,
        send_focus,
        chooser_click,
        mode_click,
        settings_click,
        send_click,
        stop,
        stop_click,
    } = targets;
    let mut row = composer_row_base();
    row = row.child(primary_control(
        theme,
        view,
        layout.chooser_width,
        &chooser_focus,
        settings_click,
        chooser_click,
    ));
    if layout.mode_width > 0.0 {
        row = row.child(mode_slot(
            theme,
            view,
            layout.mode_width,
            mode_changing,
            mode_focus,
            mode_click,
        ));
    }
    row = row.child(action_slot(
        theme,
        view,
        layout,
        &send_focus,
        stop,
        stop_click,
        send_click,
    ));
    row.child(popup)
}

fn composer_row_base() -> Div {
    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .w_full()
        .h(px(COMPOSER_ROW_HEIGHT))
        .gap(px(COMPOSER_ROW_GAP))
        .px(px(COMPOSER_ROW_PADDING_X))
}

fn primary_control(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    settings_click: ClickAction,
    chooser_click: ClickAction,
) -> Stateful<Div> {
    if view.provider_line.show_settings_control {
        settings_button(theme, width, focus, settings_click)
    } else {
        chooser_button(theme, view, width, focus, chooser_click)
    }
}

fn mode_slot(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    mode_changing: bool,
    focus: FocusHandle,
    click: ClickAction,
) -> Stateful<Div> {
    let mut label = view
        .mode_label
        .unwrap_or(chooser_texts::PERMISSION_MODE_LABEL)
        .to_string();
    if mode_changing {
        label.push_str(chooser_texts::MODE_CHANGING_LABEL);
    }
    mode_view::mode_control(theme, &label, focus, click, width, view.mode_known)
}

fn action_slot(
    theme: &Theme,
    view: &ChooserViewModel,
    layout: ComposerRowLayout,
    focus: &FocusHandle,
    stop: Option<StopButtonInput>,
    stop_click: Option<ClickAction>,
    send_click: ClickAction,
) -> AnyElement {
    match (stop, stop_click) {
        (Some(stop), Some(click)) => {
            let button = crate::stop_line_view::render_composer_stop_button(
                theme,
                &stop,
                focus,
                move |event, window, cx| click(event, window, cx),
            );
            div()
                .w(px(layout.send_width))
                .flex()
                .justify_end()
                .child(button)
                .into_any_element()
        }
        _ => send_button(theme, view, layout.send_width, focus, send_click).into_any_element(),
    }
}

#[cfg(test)]
#[path = "chooser_view_tests.rs"]
mod tests;
