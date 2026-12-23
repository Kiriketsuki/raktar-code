use crate::list_panel::{ListPanelView, PickerMode};
use crate::open_parts_state::OpenPartsState;
use crate::panel_model::{PanelModel, select_at, step};
use gpui::{Context, Entity, Window};

pub use crate::list_panel::ListEvent as PickerEvent;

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

impl PanelModel for PickerList {
    type Entry = PickerEntry;

    fn load(entries: Vec<PickerEntry>, selected: Option<usize>) -> Self {
        Self::new(entries, selected)
    }

    fn entries(&self) -> &[PickerEntry] {
        &self.entries
    }

    fn active_index(&self) -> Option<usize> {
        self.selected
    }

    fn move_down(self) -> Self {
        Self {
            selected: step(&self.entries, self.selected, true, |entry| entry.enabled),
            ..self
        }
    }

    fn move_up(self) -> Self {
        Self {
            selected: step(&self.entries, self.selected, false, |entry| entry.enabled),
            ..self
        }
    }

    fn select_at(&self, index: usize) -> Option<usize> {
        select_at(&self.entries, index, |entry| entry.enabled)
    }

    fn label(entry: &PickerEntry) -> &str {
        &entry.label
    }

    fn enabled(entry: &PickerEntry) -> bool {
        entry.enabled
    }
}

impl ListPanelView<PickerMode> {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        Self::new_with_parts(cx, open_parts)
    }

    pub fn open(
        &mut self,
        entries: Vec<PickerEntry>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_model(entries, selected, window, cx);
    }
}
