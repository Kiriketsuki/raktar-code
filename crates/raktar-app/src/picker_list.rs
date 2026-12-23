use crate::list_panel::{ListPanelState, PanelHost, render_panel};
use crate::open_parts_state::OpenPartsState;
use crate::panel_model::{PanelModel, select_at, step};
use crate::shared_texts::PICKER_LIST_LABEL;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, Role, Subscription, Window};

pub use crate::list_panel::ListEvent as PickerEvent;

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

pub struct PickerListView {
    panel: ListPanelState<PickerList>,
    _release: Subscription,
}

impl EventEmitter<PickerEvent> for PickerListView {}

impl PanelHost for PickerListView {
    type Model = PickerList;

    const CONTAINER_ROLE: Role = Role::ListBox;
    const ROW_ROLE: Role = Role::ListBoxOption;
    const LABEL: &'static str = PICKER_LIST_LABEL;
    const PREFIX: &'static str = "picker-entry";

    fn panel(&self) -> &ListPanelState<PickerList> {
        &self.panel
    }

    fn panel_mut(&mut self) -> &mut ListPanelState<PickerList> {
        &mut self.panel
    }
}

impl PickerListView {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        let (panel, release): (ListPanelState<PickerList>, Subscription) =
            ListPanelState::new(cx, open_parts, <Self as PanelHost>::PREFIX);
        Self {
            panel,
            _release: release,
        }
    }

    pub fn open(
        &mut self,
        entries: Vec<PickerEntry>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel_open_model(entries, selected, window, cx);
    }

    pub fn is_open(&self) -> bool {
        self.panel_is_open()
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel_close(window, cx);
    }
}

impl Render for PickerListView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_panel(self, window, cx)
    }
}
