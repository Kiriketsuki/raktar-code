pub use crate::list_panel::ListEvent as PickerEvent;
use crate::list_panel::{ListPanelView, ListRow, PickerMode, select_at, step};
use gpui::{Context, Window};
pub type PickerListView = ListPanelView<PickerMode>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerEntry {
    pub label: String,
    pub enabled: bool,
}
impl PickerEntry {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
        }
    }
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
    fn row(self) -> ListRow {
        ListRow {
            label: self.label,
            enabled: self.enabled,
            destructive: false,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PickerList {
    entries: Vec<PickerEntry>,
    selected: Option<usize>,
}
impl PickerList {
    pub fn new(entries: Vec<PickerEntry>, selected: Option<usize>) -> Self {
        let selected =
            selected.filter(|index| entries.get(*index).is_some_and(|entry| entry.enabled));
        Self { entries, selected }
    }
    pub fn entries(&self) -> &[PickerEntry] {
        &self.entries
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn move_down(self) -> Self {
        Self {
            selected: step(&self.entries, self.selected, true, |entry| entry.enabled),
            ..self
        }
    }
    pub fn move_up(self) -> Self {
        Self {
            selected: step(&self.entries, self.selected, false, |entry| entry.enabled),
            ..self
        }
    }
    pub fn select(&self) -> Option<usize> {
        self.selected
    }
    pub fn select_at(&self, index: usize) -> Option<usize> {
        select_at(&self.entries, index, |entry| entry.enabled)
    }
}
impl ListPanelView<PickerMode> {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::from_rows(cx)
    }
    pub fn open(
        &mut self,
        entries: Vec<PickerEntry>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = entries.into_iter().map(PickerEntry::row).collect();
        self.open_rows(rows, selected, window, cx);
    }
}
