use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::panel_model::PanelModel;
use crate::shared_texts::{DISABLED_DESCRIPTION, MENU_LABEL, PICKER_LIST_LABEL};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent,
    MouseDownEvent, Role, Stateful, Window, div, px, rgb,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListEvent {
    Selected(usize),
    Dismissed,
}

#[doc(hidden)]
pub struct MenuMode;

#[doc(hidden)]
pub struct PickerMode;

pub trait PanelMode: 'static {
    type Model: PanelModel;

    const CONTAINER_ROLE: Role;
    const ROW_ROLE: Role;
    const LABEL: &'static str;
    const PREFIX: &'static str;
}

impl PanelMode for MenuMode {
    type Model = crate::menu::Menu;

    const CONTAINER_ROLE: Role = Role::Menu;
    const ROW_ROLE: Role = Role::MenuItem;
    const LABEL: &'static str = MENU_LABEL;
    const PREFIX: &'static str = "menu-entry";
}

impl PanelMode for PickerMode {
    type Model = crate::picker_list::PickerList;

    const CONTAINER_ROLE: Role = Role::ListBox;
    const ROW_ROLE: Role = Role::ListBoxOption;
    const LABEL: &'static str = PICKER_LIST_LABEL;
    const PREFIX: &'static str = "picker-entry";
}

pub struct ListPanelView<M: PanelMode> {
    model: M::Model,
    open: bool,
    focus_handle: FocusHandle,
    focus_return: FocusReturn,
    open_parts: Entity<OpenPartsState>,
    part_id: String,
}

impl<M: PanelMode> EventEmitter<ListEvent> for ListPanelView<M> {}

impl<M: PanelMode> ListPanelView<M> {
    pub(crate) fn new_with_parts(
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
    ) -> Self {
        Self {
            model: <M::Model as Default>::default(),
            open: false,
            focus_handle: cx.focus_handle().tab_stop(true),
            focus_return: FocusReturn::new(),
            open_parts,
            part_id: format!("{}-{}", M::PREFIX, cx.entity_id().as_u64()),
        }
    }

    pub(crate) fn open_model(
        &mut self,
        entries: Vec<<M::Model as PanelModel>::Entry>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open {
            self.focus_return.remember(window, cx);
        }
        self.model = <M::Model as PanelModel>::load(entries, selected);
        self.open = true;
        window.focus(&self.focus_handle, cx);
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.close_from_state(window, cx));
            if updated.is_err() {
                // The view is gone, so no part is left to close.
            }
        });
        let part_id = self.part_id.clone();
        self.open_parts
            .update(cx, |state, _| state.open(part_id, handler));
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            let restore_focus = self.is_top(cx);
            self.remove_part(cx);
            self.finish_close(window, cx, true, restore_focus);
        }
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.finish_close(window, cx, true, true);
        }
    }

    fn is_top(&self, cx: &Context<Self>) -> bool {
        let part_id = self.part_id.clone();
        self.open_parts
            .read_with(cx, |state, _| state.top() == Some(part_id.as_str()))
    }

    fn remove_part(&mut self, cx: &mut Context<Self>) {
        let part_id = self.part_id.clone();
        self.open_parts.update(cx, |state, _| state.close(&part_id));
    }

    fn finish_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        dismissed: bool,
        restore_focus: bool,
    ) {
        self.open = false;
        if restore_focus {
            self.focus_return.restore(window, cx);
        }
        if dismissed {
            cx.emit(ListEvent::Dismissed);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if handle_escape_key(&self.open_parts, event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if key == "down" {
            cx.stop_propagation();
            let model = std::mem::take(&mut self.model);
            self.model = model.move_down();
            cx.notify();
        } else if key == "up" {
            cx.stop_propagation();
            let model = std::mem::take(&mut self.model);
            self.model = model.move_up();
            cx.notify();
        } else if key == "enter" && !event.keystroke.modifiers.modified() {
            cx.stop_propagation();
            if let Some(index) = self.model.active_index() {
                self.select_at(index, window, cx);
            }
        }
    }

    fn select_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || self.model.select_at(index).is_none() {
            return;
        }
        let restore_focus = self.is_top(cx);
        self.remove_part(cx);
        self.open = false;
        if restore_focus {
            self.focus_return.restore(window, cx);
        }
        cx.emit(ListEvent::Selected(index));
        cx.notify();
    }

    fn render_row(
        index: usize,
        entry: &<M::Model as PanelModel>::Entry,
        selected: bool,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = <M::Model as PanelModel>::label(entry).to_string();
        let enabled = <M::Model as PanelModel>::enabled(entry);
        let destructive = <M::Model as PanelModel>::destructive(entry);
        let color = if destructive {
            rgb(palette.danger)
        } else {
            rgb(palette.foreground)
        };
        let prefix = M::PREFIX;
        let mut element = div()
            .id((prefix, index))
            .role(M::ROW_ROLE)
            .aria_label(label.clone())
            .aria_selected(selected)
            .debug_selector(move || format!("{prefix}-{index}"))
            .text_color(color)
            .child(label);
        if selected {
            element = element.bg(rgb(palette.sidebar)).aria_active_descendant();
        }
        if enabled {
            element = element.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.select_at(index, window, cx);
            }));
        } else {
            element = element.aria_description(DISABLED_DESCRIPTION);
        }
        element
    }
}

impl<M: PanelMode> Render for ListPanelView<M> {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        if !self.open {
            return div().into_any_element();
        }
        let active = self.model.active_index();
        let rows: Vec<AnyElement> = self
            .model
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                Self::render_row(index, entry, active == Some(index), palette, cx)
                    .into_any_element()
            })
            .collect();
        div()
            .id("shared-list-panel")
            .role(M::CONTAINER_ROLE)
            .aria_label(M::LABEL)
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.on_key(event, window, cx)
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                if this.is_open() {
                    this.close(window, cx);
                    cx.stop_propagation();
                }
            }))
            .w(px(theme::PANEL_WIDTH))
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }
}
