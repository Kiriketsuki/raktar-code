use crate::control_look::{ControlLook, apply_control_look, trap_tab_key, window_focus_origin};
use crate::control_look_rule::FocusOrigin;
use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::panel_model::PanelModel;
use crate::scroll_bar_view::OPEN_LIST_KEY_CONTEXT;
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, Role, Stateful, Subscription, Window, div, px, rgb,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListEvent {
    Selected(usize),
    Dismissed,
}

pub(crate) struct ListPanelState<M: PanelModel> {
    model: M,
    open: bool,
    focus_handle: FocusHandle,
    focus_return: FocusReturn,
    open_parts: Entity<OpenPartsState>,
    part_id: String,
    last_select_by_keyboard: bool,
}

impl<M: PanelModel> ListPanelState<M> {
    pub(crate) fn new<V: 'static>(
        cx: &mut Context<V>,
        open_parts: Entity<OpenPartsState>,
        prefix: &'static str,
    ) -> (Self, Subscription) {
        let part_id = format!("{prefix}-{}", cx.entity_id().as_u64());
        let release_parts = open_parts.clone();
        let release_id = part_id.clone();
        let release = cx.on_release(move |_view, cx| {
            release_parts.update(cx, |state, _| state.close(&release_id));
        });
        let state = Self {
            model: <M as Default>::default(),
            open: false,
            focus_handle: cx.focus_handle(),
            focus_return: FocusReturn::new(),
            open_parts,
            part_id,
            last_select_by_keyboard: false,
        };
        (state, release)
    }

    pub(crate) fn last_select_by_keyboard(&self) -> bool {
        self.last_select_by_keyboard
    }

    pub(crate) fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }
}

pub(crate) trait PanelHost: Sized + EventEmitter<ListEvent> + 'static {
    type Model: PanelModel;

    const CONTAINER_ROLE: Role;
    const ROW_ROLE: Role;
    const LABEL: &'static str;
    const PREFIX: &'static str;

    fn panel(&self) -> &ListPanelState<Self::Model>;

    fn panel_mut(&mut self) -> &mut ListPanelState<Self::Model>;

    fn panel_open_model(
        &mut self,
        entries: Vec<<Self::Model as PanelModel>::Entry>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panel().open {
            self.panel_mut().focus_return.remember(window, cx);
        }
        {
            let state = self.panel_mut();
            state.model = <Self::Model as PanelModel>::load(entries, selected);
            state.open = true;
            window.focus(&state.focus_handle, cx);
        }
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.panel_close_from_state(window, cx));
            if updated.is_err() {
                // The view is gone, so no part is left to close.
            }
        });
        let part_id = self.panel().part_id.clone();
        let open_parts = self.panel().open_parts.clone();
        open_parts.update(cx, |state, _| state.open(part_id, handler));
        cx.notify();
    }

    fn panel_is_open(&self) -> bool {
        self.panel().open
    }

    fn panel_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel().open {
            let restore_focus = self.panel_is_top(cx);
            self.panel_remove_part(cx);
            self.panel_finish_close(window, cx, restore_focus);
        }
    }

    fn panel_close_without_restore(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.panel().open {
            self.panel_remove_part(cx);
            self.panel_mut().open = false;
            cx.notify();
        }
    }

    fn panel_close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel().open {
            self.panel_finish_close(window, cx, true);
        }
    }

    fn panel_is_top(&self, cx: &Context<Self>) -> bool {
        let part_id = self.panel().part_id.clone();
        self.panel()
            .open_parts
            .read_with(cx, |state, _| state.top() == Some(part_id.as_str()))
    }

    fn panel_remove_part(&mut self, cx: &mut Context<Self>) {
        let part_id = self.panel().part_id.clone();
        let open_parts = self.panel().open_parts.clone();
        open_parts.update(cx, |state, _| state.close(&part_id));
    }

    fn panel_finish_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        restore_focus: bool,
    ) {
        self.panel_mut().open = false;
        if restore_focus {
            self.panel_mut().focus_return.restore(window, cx);
        }
        cx.emit(ListEvent::Dismissed);
        cx.notify();
    }

    fn panel_on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panel().open {
            return;
        }
        if trap_tab_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            let open_parts = self.panel().open_parts.clone();
            if handle_escape_key(&open_parts, event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if key == "down" {
            cx.stop_propagation();
            let model = std::mem::take(&mut self.panel_mut().model);
            self.panel_mut().model = model.move_down();
            cx.notify();
        } else if key == "up" {
            cx.stop_propagation();
            let model = std::mem::take(&mut self.panel_mut().model);
            self.panel_mut().model = model.move_up();
            cx.notify();
        } else if matches!(key, "enter" | "space" | " ") && !event.keystroke.modifiers.modified() {
            cx.stop_propagation();
            if !crate::x11_held_key::key_event_is_held(event, window, cx)
                && key == "enter"
                && let Some(index) = self.panel().model.active_index()
            {
                self.panel_select_at(index, true, window, cx);
            }
        }
    }

    fn panel_select_at(
        &mut self,
        index: usize,
        by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panel().open || self.panel().model.select_at(index).is_none() {
            return;
        }
        let restore_focus = self.panel_is_top(cx);
        self.panel_remove_part(cx);
        let state = self.panel_mut();
        state.open = false;
        state.last_select_by_keyboard = by_keyboard;
        if restore_focus {
            state.focus_return.restore(window, cx);
        }
        cx.emit(ListEvent::Selected(index));
        cx.notify();
    }
}

fn render_row_reason(reason: &str, palette: Palette) -> Div {
    div()
        .text_size(px(theme::SIDEBAR_STATUS_FONT_SIZE))
        .text_color(rgb(palette.muted_foreground))
        .child(reason.to_string())
}

fn wire_row_click<V: PanelHost>(
    element: Stateful<Div>,
    index: usize,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    element
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.panel_select_at(index, event.is_keyboard(), window, cx);
        }))
}

fn render_panel_row<V: PanelHost>(
    index: usize,
    entry: &<V::Model as PanelModel>::Entry,
    selected: bool,
    palette: Palette,
    origin: FocusOrigin,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let label = <V::Model as PanelModel>::label(entry).to_string();
    let enabled = <V::Model as PanelModel>::enabled(entry);
    let destructive = <V::Model as PanelModel>::destructive(entry);
    let disabled_reason = (!enabled)
        .then(|| <V::Model as PanelModel>::disabled_reason(entry))
        .flatten();
    let color = if destructive {
        rgb(palette.danger)
    } else {
        rgb(palette.foreground)
    };
    let prefix = V::PREFIX;
    let mut element = div()
        .id((prefix, index))
        .role(V::ROW_ROLE)
        .aria_label(label.clone())
        .aria_selected(selected)
        .debug_selector(move || format!("{prefix}-{index}"))
        .flex()
        .flex_col()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .text_size(px(theme::TEXT_SIZE_BODY))
        .text_color(color)
        .child(label);
    if let Some(reason) = disabled_reason {
        element = element.child(render_row_reason(reason, palette));
    }
    if selected {
        element = element.bg(rgb(palette.sidebar)).aria_active_descendant();
    }
    if enabled {
        element = wire_row_click(element, index, cx);
    }
    let look = ControlLook::row(palette, origin, enabled).with_disabled_reason(disabled_reason);
    apply_control_look(element, None, look)
}

fn render_panel_container<V: PanelHost>(
    rows: Vec<AnyElement>,
    focus_handle: FocusHandle,
    palette: Palette,
    cx: &mut Context<V>,
) -> AnyElement {
    div()
        .id("shared-list-panel")
        .accessibility_id("shared-list-panel")
        .occlude()
        .role(V::CONTAINER_ROLE)
        .aria_label(V::LABEL)
        .key_context(OPEN_LIST_KEY_CONTEXT)
        .track_focus(&focus_handle)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            this.panel_on_key(event, window, cx)
        }))
        .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
            if this.panel().open {
                this.panel_close(window, cx);
                cx.stop_propagation();
            }
        }))
        .w(px(theme::PANEL_WIDTH))
        .bg(rgb(palette.panel))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .py(px(theme::COMPOSER_GAP))
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
}

pub(crate) fn render_panel<V: PanelHost>(
    view: &mut V,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let palette = theme::palette_for(cx);
    let origin = window_focus_origin(window, cx);
    if !view.panel().open {
        return div().into_any_element();
    }
    let active = view.panel().model.active_index();
    let rows: Vec<AnyElement> = view
        .panel()
        .model
        .entries()
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            render_panel_row::<V>(index, entry, active == Some(index), palette, origin, cx)
                .into_any_element()
        })
        .collect();
    let focus_handle = view.panel().focus_handle.clone();
    render_panel_container::<V>(rows, focus_handle, palette, cx)
}
