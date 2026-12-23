use crate::list_panel::{ListPanelView, MenuMode};
use crate::open_parts_state::OpenPartsState;
use crate::panel_model::{PanelModel, select_at, step};
use gpui::{Context, Entity, Window};

pub use crate::list_panel::ListEvent as MenuEvent;

pub type MenuView = ListPanelView<MenuMode>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub enabled: bool,
    pub destructive: bool,
}

impl MenuEntry {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
            destructive: false,
        }
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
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
}

impl ListPanelView<MenuMode> {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        Self::new_with_parts(cx, open_parts)
    }

    pub fn open(&mut self, entries: Vec<MenuEntry>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_model(entries, None, window, cx);
    }
}
