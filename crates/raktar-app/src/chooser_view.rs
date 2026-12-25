//! GPUI chooser, list and composer row of spec 10 B6 to B9, B78 to B80 and B91.

use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, MouseDownEvent, ParentElement, Render, Role, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, Window, div, point, px, rgb,
};

use crate::chooser_keys::{
    ChooserAction, ChooserKey, ChooserOpenState, OpenPanel, chooser_key_action,
    highlight_child_index, scroll_target_for_key,
};
use crate::chooser_list_view::{
    chooser_button, list_max_height, model_header, model_row_element, panel_ids, send_button,
    settings_button,
};
use crate::chooser_model::{ChooserViewModel, ModelRow, ProviderLine};
use crate::chooser_texts;
use crate::composer_row_layout::{ComposerRowLayout, PopupPlacement, PopupVertical};
use crate::control_look::{
    control_focus_handle, cycle_focus_handles, is_plain_tab_key, record_keyboard_focus_step,
    window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::mode_view;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::permission_mode_view::ModeRow;
use crate::stop_host::StopButtonInput;
use crate::theme::{
    COMPOSER_ROW_GAP, COMPOSER_ROW_HEIGHT, COMPOSER_ROW_PADDING_X, CONTENT_GAP, CONTROL_PADDING_X,
    CONTROL_PADDING_Y, PANEL_WIDTH, TEXT_SIZE_BODY, Theme,
};

const CHOOSER_PART_ID: &str = "composer-chooser-list";
const CHOOSER_SCROLL_ID: &str = "composer-chooser-scroll";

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
    pub placement: PopupPlacement,
}

pub(crate) struct PopupContent {
    pub data: PopupData,
    pub return_focus: FocusHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopupAnchor {
    Chooser,
    Mode,
    BelowMode,
}

pub struct ChooserPopupView {
    model_rows: Vec<ModelRow>,
    mode_rows: Vec<ModeRow>,
    open: ChooserOpenState,
    provider_line: Option<ProviderLine>,
    mode_label: Option<String>,
    mode_changing: bool,
    mode_known: bool,
    placement: PopupPlacement,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    mode_header_focus: FocusHandle,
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
            placement: PopupPlacement::default(),
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            mode_header_focus: control_focus_handle(cx),
            open_parts,
            return_focus: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.panel != OpenPanel::None
    }

    pub(crate) fn handle_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_open() {
            return false;
        }
        if self.open.panel == OpenPanel::Models && self.provider_line.is_some() && self.mode_known {
            let handles = [self.focus_handle.clone(), self.mode_header_focus.clone()];
            if cycle_focus_handles(&handles, backwards, window, cx) == Some(1) {
                self.scroll.scroll_to_item(0);
            }
            return true;
        }
        window.focus(&self.focus_handle, cx);
        record_keyboard_focus_step(window, cx);
        true
    }

    pub(crate) fn open_models(
        &mut self,
        content: PopupContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_with(content, OpenPanel::Models, window, cx);
    }

    pub(crate) fn open_modes(
        &mut self,
        content: PopupContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_with(content, OpenPanel::Modes, window, cx);
    }

    fn open_with(
        &mut self,
        content: PopupContent,
        panel: OpenPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_data(content.data);
        self.return_focus = Some(content.return_focus);
        self.open = match panel {
            OpenPanel::Models => ChooserOpenState::open_models(&self.model_rows),
            _ => ChooserOpenState::open_modes(&self.mode_rows),
        };
        self.scroll.set_offset(point(px(0.0), px(0.0)));
        self.scroll_to_mark();
        self.register_part(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn refresh(&mut self, data: PopupData, cx: &mut Context<Self>) {
        let marked = self.open.highlighted_id.clone();
        self.apply_data(data);
        self.open = self
            .open
            .clone()
            .reconcile(&self.model_rows, &self.mode_rows);
        if self.open.highlighted_id != marked {
            self.scroll_to_mark();
        }
        cx.notify();
    }

    fn apply_data(&mut self, data: PopupData) {
        self.model_rows = data.models;
        self.mode_rows = data.modes;
        self.provider_line = data.provider_line;
        self.mode_label = Some(data.mode_label);
        self.mode_changing = data.mode_changing;
        self.mode_known = data.mode_known;
        self.placement = data.placement;
    }

    pub(crate) fn placement(&self) -> PopupPlacement {
        self.placement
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
        self.scroll_to_mark();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn scroll_to_mark(&self) {
        let has_header = self.provider_line.is_some();
        if let Some(index) =
            highlight_child_index(&self.open, &self.model_rows, &self.mode_rows, has_header)
        {
            self.scroll.scroll_to_item(index);
        }
    }

    fn scroll_to_key(&self, key: ChooserKey) {
        let has_header = self.provider_line.is_some();
        if let Some(index) = scroll_target_for_key(
            &self.open,
            &self.model_rows,
            &self.mode_rows,
            has_header,
            key,
        ) {
            self.scroll.scroll_to_item(index);
        }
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

    fn on_capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_plain_tab_key(event) {
            if crate::text_field::text_field_composition_open(window, cx) {
                return;
            }
            self.handle_tab(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        } else if event.keystroke.key.as_str() == "escape" {
            let parts = self.open_parts.clone();
            if handle_escape_key(&parts, event, window, cx) {
                cx.stop_propagation();
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode_header_focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        let Some(key) = key_from_text(event.keystroke.key.as_str()) else {
            return;
        };
        if event.is_held && matches!(key, ChooserKey::Enter | ChooserKey::Space) {
            cx.stop_propagation();
            return;
        }
        let (next, action) = chooser_key_action(&self.open, &self.model_rows, &self.mode_rows, key);
        match action {
            ChooserAction::None => {
                self.open = next;
            }
            ChooserAction::Highlighted(_) => {
                self.open = next;
                self.scroll_to_key(key);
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

    fn panel_children(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let origin = window_focus_origin(window, cx);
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
                let mut mode_control = mode_view::mode_header_control(
                    theme,
                    &mode_text,
                    &self.mode_header_focus,
                    self.mode_known,
                    origin,
                );
                if self.mode_known {
                    mode_control =
                        mode_control.on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.show_modes(window, cx);
                        }));
                }
                children.push(model_header(theme, &line, mode_control).into_any_element());
            }
            render_model_rows(theme, self, origin, cx, &mut children);
        } else {
            render_mode_rows(theme, self, origin, cx, &mut children);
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

fn render_model_rows(
    theme: &Theme,
    view: &mut ChooserPopupView,
    origin: FocusOrigin,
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
            origin,
        );
        if row.enabled {
            let provider_id = row.provider_id.clone();
            let model_id = row.model_id.clone();
            element = element.on_click(cx.listener(
                move |this: &mut ChooserPopupView, _: &ClickEvent, window, cx| {
                    this.choose_model(provider_id.clone(), model_id.clone(), window, cx);
                },
            ));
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
    origin: FocusOrigin,
    cx: &mut Context<ChooserPopupView>,
    children: &mut Vec<AnyElement>,
) {
    let rows = view.mode_rows.clone();
    let active = view.open.highlighted_id.clone();
    for row in rows {
        let mut element = mode_view::mode_row(
            theme,
            &row,
            active.as_deref() == Some(row.mode.as_str()),
            origin,
        );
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

fn popup_max_height(placement: PopupPlacement, window: &Window) -> f32 {
    match placement.vertical {
        PopupVertical::AboveField | PopupVertical::BelowControl => placement.max_height,
        PopupVertical::AboveControl if placement.max_height > 0.0 => placement.max_height,
        PopupVertical::AboveControl => list_max_height(window),
    }
}

fn position_popup(panel: Stateful<Div>, placement: PopupPlacement) -> Stateful<Div> {
    let panel = if placement.align_right {
        panel.right(px(0.0))
    } else {
        panel.left(px(0.0))
    };
    match placement.vertical {
        PopupVertical::BelowControl => panel.top(px(COMPOSER_ROW_HEIGHT + COMPOSER_ROW_GAP)),
        PopupVertical::AboveField => {
            let bottom = COMPOSER_ROW_HEIGHT + placement.field_height + 2.0 * CONTENT_GAP;
            panel.bottom(px(bottom))
        }
        PopupVertical::AboveControl => panel.bottom(px(COMPOSER_ROW_HEIGHT + COMPOSER_ROW_GAP)),
    }
}

fn popup_scroll_area(scroll: &ScrollHandle, children: Vec<AnyElement>) -> Stateful<Div> {
    // The scroll is inside of the border, so a row at the end shows in full.
    div()
        .id(CHOOSER_SCROLL_ID)
        .flex()
        .flex_col()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .children(children)
}

impl Render for ChooserPopupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open() {
            return div().into_any_element();
        }
        let theme = crate::main_window::current_theme(cx);
        let (id, label) = panel_ids(self.open.panel);
        let children = self.panel_children(&theme, window, cx);
        let max_height = popup_max_height(self.placement, window);
        let panel = div()
            .id(id)
            .debug_selector(|| id.to_string())
            .accessibility_id(id)
            .role(Role::ListBox)
            .aria_label(label)
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(ChooserPopupView::on_capture_key))
            .on_key_down(cx.listener(ChooserPopupView::on_key))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                if this.is_open() {
                    this.close_by_user(window, cx);
                    cx.stop_propagation();
                }
            }))
            .absolute()
            .w(px(PANEL_WIDTH))
            .max_h(px(max_height))
            .occlude()
            .flex()
            .flex_col()
            .bg(rgb(theme.palette.panel))
            .border_1()
            .border_color(rgb(theme.palette.border))
            .rounded_md()
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .child(popup_scroll_area(&self.scroll, children));
        position_popup(panel, self.placement).into_any_element()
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
    pub queue_edit: Option<crate::queue_edit_model::QueueEditButtonState>,
    pub popup_anchor: PopupAnchor,
    pub focus_origin: FocusOrigin,
}

pub(crate) fn render_composer_row(
    theme: &Theme,
    view: &ChooserViewModel,
    layout: ComposerRowLayout,
    mode_changing: bool,
    mut popup: Option<Entity<ChooserPopupView>>,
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
        queue_edit,
        popup_anchor,
        focus_origin,
    } = targets;
    crate::x11_key_proof_log::record_focus_tag("send", &send_focus);
    if layout.mode_width > 0.0 {
        crate::x11_key_proof_log::record_focus_tag("mode", &mode_focus);
    }
    let mut row = composer_row_base();
    let mut chooser_slot = div().relative().child(primary_control(
        theme,
        view,
        layout.chooser_width,
        &chooser_focus,
        focus_origin,
        settings_click,
        chooser_click,
    ));
    let mut mode_dom = div().relative();
    if layout.mode_width > 0.0 {
        mode_dom = mode_dom.child(mode_view::mode_slot(
            theme,
            view,
            layout.mode_width,
            mode_changing,
            mode_focus,
            focus_origin,
            mode_click,
        ));
    }
    if popup_anchor == PopupAnchor::Mode
        && layout.mode_width > 0.0
        && let Some(popup) = popup.take()
    {
        mode_dom = mode_dom.child(popup);
    }
    if let Some(popup) = popup.take() {
        chooser_slot = chooser_slot.child(popup);
    }
    row = row.child(chooser_slot);
    if layout.mode_width > 0.0 {
        row = row.child(mode_dom);
    }
    let action = match queue_edit {
        Some(edit) => crate::queue_view::render_queue_save_button(
            theme,
            &edit,
            layout.send_width,
            &send_focus,
            focus_origin,
            send_click,
        )
        .into_any_element(),
        None => action_slot(
            theme,
            view,
            layout,
            &send_focus,
            focus_origin,
            stop,
            stop_click,
            send_click,
        ),
    };
    row.child(action)
}

pub(crate) struct BelowModeRowTargets {
    pub mode_changing: bool,
    pub popup: Option<Entity<ChooserPopupView>>,
    pub mode_focus: FocusHandle,
    pub focus_origin: FocusOrigin,
    pub mode_click: ClickAction,
}

pub(crate) fn render_below_mode_row(
    theme: &Theme,
    view: &ChooserViewModel,
    layout: ComposerRowLayout,
    targets: BelowModeRowTargets,
) -> Option<Div> {
    if layout.below_mode_width <= 0.0 {
        return None;
    }
    let BelowModeRowTargets {
        mode_changing,
        popup,
        mode_focus,
        focus_origin,
        mode_click,
    } = targets;
    crate::x11_key_proof_log::record_focus_tag("mode", &mode_focus);
    let mut mode_dom = div().relative().child(mode_view::mode_slot(
        theme,
        view,
        layout.below_mode_width,
        mode_changing,
        mode_focus,
        focus_origin,
        mode_click,
    ));
    if let Some(popup) = popup {
        mode_dom = mode_dom.child(popup);
    }
    Some(
        div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w_full()
            .h(px(COMPOSER_ROW_HEIGHT))
            .child(mode_dom),
    )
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
        .pl(px(COMPOSER_ROW_PADDING_X))
}

fn primary_control(
    theme: &Theme,
    view: &ChooserViewModel,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    settings_click: ClickAction,
    chooser_click: ClickAction,
) -> Stateful<Div> {
    if view.provider_line.show_settings_control {
        settings_button(theme, width, focus, origin, settings_click)
    } else {
        chooser_button(theme, view, width, focus, origin, chooser_click)
    }
}

#[allow(clippy::too_many_arguments)]
fn action_slot(
    theme: &Theme,
    view: &ChooserViewModel,
    layout: ComposerRowLayout,
    focus: &FocusHandle,
    origin: FocusOrigin,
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
                origin,
                move |event, window, cx| click(event, window, cx),
            );
            div()
                .w(px(layout.send_width))
                .flex()
                .justify_end()
                .child(button)
                .into_any_element()
        }
        _ => send_button(theme, view, layout.send_width, focus, origin, send_click)
            .into_any_element(),
    }
}

#[cfg(test)]
#[path = "chooser_view_tests.rs"]
mod tests;
