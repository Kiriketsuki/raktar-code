use crate::list_panel::{ListPanelState, PanelHost, render_panel};
use crate::open_parts_state::OpenPartsState;
use crate::panel_model::{PanelModel, select_at, step};
use crate::shared_texts::MENU_LABEL;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FocusHandle, Role, Subscription, Window};

pub use crate::list_panel::ListEvent as MenuEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub enabled: bool,
    pub destructive: bool,
    pub disabled_reason: Option<String>,
}

impl MenuEntry {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
            destructive: false,
            disabled_reason: None,
        }
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    pub fn with_disabled_reason(mut self, reason: impl Into<String>) -> Self {
        self.disabled_reason = Some(reason.into());
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Menu {
    entries: Vec<MenuEntry>,
    active: Option<usize>,
}

impl Menu {
    pub fn new(entries: Vec<MenuEntry>) -> Self {
        Self {
            entries,
            active: None,
        }
    }

    pub fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn move_down(self) -> Self {
        Self {
            active: step(&self.entries, self.active, true, |entry| entry.enabled),
            ..self
        }
    }

    pub fn move_up(self) -> Self {
        Self {
            active: step(&self.entries, self.active, false, |entry| entry.enabled),
            ..self
        }
    }

    pub fn activate(&self) -> Option<usize> {
        self.active
    }

    pub fn select_at(&self, index: usize) -> Option<usize> {
        select_at(&self.entries, index, |entry| entry.enabled)
    }
}

impl PanelModel for Menu {
    type Entry = MenuEntry;

    fn load(entries: Vec<MenuEntry>, _selected: Option<usize>) -> Self {
        Self::new(entries)
    }

    fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    fn active_index(&self) -> Option<usize> {
        self.active
    }

    fn move_down(self) -> Self {
        Self {
            active: step(&self.entries, self.active, true, |entry| entry.enabled),
            ..self
        }
    }

    fn move_up(self) -> Self {
        Self {
            active: step(&self.entries, self.active, false, |entry| entry.enabled),
            ..self
        }
    }

    fn select_at(&self, index: usize) -> Option<usize> {
        select_at(&self.entries, index, |entry| entry.enabled)
    }

    fn label(entry: &MenuEntry) -> &str {
        &entry.label
    }

    fn enabled(entry: &MenuEntry) -> bool {
        entry.enabled
    }

    fn destructive(entry: &MenuEntry) -> bool {
        entry.destructive
    }

    fn disabled_reason(entry: &MenuEntry) -> Option<&str> {
        entry.disabled_reason.as_deref()
    }
}

pub struct MenuView {
    panel: ListPanelState<Menu>,
    _release: Subscription,
}

impl EventEmitter<MenuEvent> for MenuView {}

impl PanelHost for MenuView {
    type Model = Menu;

    const CONTAINER_ROLE: Role = Role::Menu;
    const ROW_ROLE: Role = Role::MenuItem;
    const LABEL: &'static str = MENU_LABEL;
    const PREFIX: &'static str = "menu-entry";

    fn panel(&self) -> &ListPanelState<Menu> {
        &self.panel
    }

    fn panel_mut(&mut self) -> &mut ListPanelState<Menu> {
        &mut self.panel
    }
}

impl MenuView {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        let (panel, release): (ListPanelState<Menu>, Subscription) =
            ListPanelState::new(cx, open_parts, <Self as PanelHost>::PREFIX);
        Self {
            panel,
            _release: release,
        }
    }

    pub fn open(&mut self, entries: Vec<MenuEntry>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_open_model(entries, None, window, cx);
    }

    pub fn is_open(&self) -> bool {
        self.panel_is_open()
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_close(window, cx);
    }

    pub fn close_without_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_close_without_restore(window, cx);
    }

    pub(crate) fn last_select_by_keyboard(&self) -> bool {
        self.panel.last_select_by_keyboard()
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.panel.focus_handle().clone()
    }
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_panel(self, window, cx)
    }
}
