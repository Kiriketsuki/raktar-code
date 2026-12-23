use crate::shared_texts::{DISABLED_DESCRIPTION, MENU_LABEL, PICKER_LIST_LABEL};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, EventEmitter, FocusHandle, KeyDownEvent, MouseDownEvent,
    Role, Stateful, Window, div, px, rgb,
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListEvent {
    Selected(usize),
    Dismissed,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    pub label: String,
    pub enabled: bool,
    pub destructive: bool,
}
#[doc(hidden)]
pub struct MenuMode;
#[doc(hidden)]
pub struct PickerMode;
pub trait PanelMode: 'static {
    const CONTAINER_ROLE: Role;
    const ROW_ROLE: Role;
    const LABEL: &'static str;
    const PREFIX: &'static str;
    const OUTSIDE_CLOSES: bool;
}
impl PanelMode for MenuMode {
    const CONTAINER_ROLE: Role = Role::Menu;
    const ROW_ROLE: Role = Role::MenuItem;
    const LABEL: &'static str = MENU_LABEL;
    const PREFIX: &'static str = "menu-entry";
    const OUTSIDE_CLOSES: bool = true;
}
impl PanelMode for PickerMode {
    const CONTAINER_ROLE: Role = Role::ListBox;
    const ROW_ROLE: Role = Role::ListBoxOption;
    const LABEL: &'static str = PICKER_LIST_LABEL;
    const PREFIX: &'static str = "picker-entry";
    const OUTSIDE_CLOSES: bool = false;
}
pub struct ListPanelView<M> {
    _mode: std::marker::PhantomData<M>,
    rows: Vec<ListRow>,
    active: Option<usize>,
    open: bool,
    focus_handle: FocusHandle,
}
impl<M: PanelMode> EventEmitter<ListEvent> for ListPanelView<M> {}
impl<M: PanelMode> ListPanelView<M> {
    pub(crate) fn from_rows(cx: &mut Context<Self>) -> Self {
        Self {
            _mode: std::marker::PhantomData,
            rows: Vec::new(),
            active: None,
            open: false,
            focus_handle: cx.focus_handle().tab_stop(true),
        }
    }
    pub(crate) fn open_rows(
        &mut self,
        rows: Vec<ListRow>,
        active: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = active.filter(|index| rows.get(*index).is_some_and(|row| row.enabled));
        self.rows = rows;
        self.active = active;
        self.open = true;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.emit(ListEvent::Dismissed);
            cx.notify();
        }
    }
    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            cx.stop_propagation();
            if !event.is_held {
                self.close(cx);
            }
        } else if key == "down" || key == "up" {
            self.active = step(&self.rows, self.active, key == "down", |row| row.enabled);
            cx.stop_propagation();
            cx.notify();
        } else if key == "enter" && !event.keystroke.modifiers.modified() {
            cx.stop_propagation();
            if let Some(index) = self.active {
                self.select_at(index, cx);
            }
        }
    }
    fn select_at(&mut self, index: usize, cx: &mut Context<Self>) {
        if select_at(&self.rows, index, |row| row.enabled).is_none() {
            return;
        }
        self.open = false;
        cx.emit(ListEvent::Selected(index));
        cx.notify();
    }
    fn render_row(
        index: usize,
        row: &ListRow,
        selected: bool,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let prefix = M::PREFIX;
        let color = if row.destructive {
            rgb(palette.danger)
        } else {
            rgb(palette.foreground)
        };
        let mut element = div()
            .id((prefix, index))
            .role(M::ROW_ROLE)
            .aria_label(row.label.clone())
            .aria_selected(selected)
            .debug_selector(move || format!("{prefix}-{index}"))
            .text_color(color)
            .child(row.label.clone());
        if selected {
            element = element.bg(rgb(palette.sidebar)).aria_active_descendant();
        }
        if row.enabled {
            element = element.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.select_at(index, cx);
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
        let active = self.active;
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                Self::render_row(index, row, active == Some(index), palette, cx).into_any_element()
            })
            .collect();
        let mut element = div()
            .id("shared-list-panel")
            .role(M::CONTAINER_ROLE)
            .aria_label(M::LABEL)
            .track_focus(&self.focus_handle)
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, _window, cx| this.on_key(event, cx)),
            )
            .w(px(theme::PANEL_WIDTH))
            .flex()
            .flex_col()
            .children(rows);
        if M::OUTSIDE_CLOSES {
            element = element.on_mouse_down_out(
                cx.listener(|this, _: &MouseDownEvent, _window, cx| this.close(cx)),
            );
        }
        element.into_any_element()
    }
}
pub(crate) fn step<E>(
    entries: &[E],
    active: Option<usize>,
    forward: bool,
    enabled: impl Fn(&E) -> bool,
) -> Option<usize> {
    match active {
        Some(index) if forward => {
            next_enabled(entries, index.saturating_add(1), &enabled).or(Some(index))
        }
        Some(index) => prev_enabled(entries, index, &enabled).or(Some(index)),
        None if forward => next_enabled(entries, 0, &enabled),
        None => prev_enabled(entries, entries.len(), &enabled),
    }
}
pub(crate) fn select_at<E>(
    entries: &[E],
    index: usize,
    enabled: impl Fn(&E) -> bool,
) -> Option<usize> {
    entries
        .get(index)
        .filter(|entry| enabled(entry))
        .map(|_| index)
}
fn next_enabled<E>(entries: &[E], start: usize, enabled: &impl Fn(&E) -> bool) -> Option<usize> {
    (start..entries.len()).find(|index| entries.get(*index).is_some_and(enabled))
}
fn prev_enabled<E>(entries: &[E], end: usize, enabled: &impl Fn(&E) -> bool) -> Option<usize> {
    (0..end)
        .rev()
        .find(|index| entries.get(*index).is_some_and(enabled))
}
