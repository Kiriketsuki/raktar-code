pub use crate::list_panel::ListEvent as MenuEvent;
use crate::list_panel::{ListPanelView, ListRow, MenuMode, select_at, step};
use gpui::{Context, Window};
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
    fn row(self) -> ListRow {
        ListRow {
            label: self.label,
            enabled: self.enabled,
            destructive: self.destructive,
        }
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
impl ListPanelView<MenuMode> {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::from_rows(cx)
    }
    pub fn open(&mut self, entries: Vec<MenuEntry>, window: &mut Window, cx: &mut Context<Self>) {
        let rows = entries.into_iter().map(MenuEntry::row).collect();
        self.open_rows(rows, None, window, cx);
    }
}
