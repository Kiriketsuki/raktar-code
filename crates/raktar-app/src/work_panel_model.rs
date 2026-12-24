//! Pure work panel view model of spec 16 B1 to B13, B52, B53 and B67.

use std::collections::BTreeMap;

use crate::theme::{
    SIDEBAR_WIDTH, WORK_PANEL_CHAT_MIN_WIDTH, WORK_PANEL_NARROW_MAX_WIDTH,
    WORK_PANEL_NARROW_PERCENT, WORK_PANEL_NARROW_WINDOW_WIDTH, WORK_PANEL_OVERLAY_MAX_WIDTH,
    WORK_PANEL_OVERLAY_MAX_WINDOW_WIDTH, WORK_PANEL_OVERLAY_MIN_WIDTH, WORK_PANEL_OVERLAY_PERCENT,
    WORK_PANEL_WIDTH,
};
use crate::work_panel_texts;

const PERCENT_SCALE: i32 = 100;
const PERCENT_ROUND_HALF: i32 = 50;
const NO_WIDTH: i32 = 0;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkPanelThreadKey {
    pub environment_id: String,
    pub thread_id: String,
}

impl WorkPanelThreadKey {
    pub fn new(environment_id: impl Into<String>, thread_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            thread_id: thread_id.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkPanelTabKey {
    Preview(String),
    Diff,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkPanelTab {
    Preview {
        file_path: String,
        line_target: Option<u32>,
    },
    Diff,
}

impl WorkPanelTab {
    pub fn preview(file_path: impl Into<String>) -> Self {
        Self::Preview {
            file_path: file_path.into(),
            line_target: None,
        }
    }

    pub fn preview_at(file_path: impl Into<String>, line_target: Option<u32>) -> Self {
        Self::Preview {
            file_path: file_path.into(),
            line_target,
        }
    }

    pub fn diff() -> Self {
        Self::Diff
    }

    pub fn key(&self) -> WorkPanelTabKey {
        match self {
            Self::Preview { file_path, .. } => WorkPanelTabKey::Preview(file_path.clone()),
            Self::Diff => WorkPanelTabKey::Diff,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::Preview { file_path, .. } => preview_title(file_path),
            Self::Diff => work_panel_texts::DIFF_TAB_TITLE.to_string(),
        }
    }

    pub fn preview_line_target(&self) -> Option<u32> {
        match self {
            Self::Preview { line_target, .. } => *line_target,
            Self::Diff => None,
        }
    }
}

fn preview_title(file_path: &str) -> String {
    file_path
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or(file_path)
        .to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkPanelThreadState {
    open: bool,
    tabs: Vec<WorkPanelTab>,
    active: Option<usize>,
}

impl WorkPanelThreadState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn tabs(&self) -> &[WorkPanelTab] {
        &self.tabs
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn active_tab(&self) -> Option<&WorkPanelTab> {
        let index = self.active?;
        self.tabs.get(index)
    }

    pub fn set_open(self, open: bool) -> Self {
        Self { open, ..self }
    }

    pub fn toggled(self, has_project: bool) -> Self {
        if !has_project {
            return self;
        }
        let open = !self.open;
        Self { open, ..self }
    }

    pub fn open_preview(mut self, file_path: impl Into<String>, line_target: Option<u32>) -> Self {
        let file_path = file_path.into();
        let existing = self.tabs.iter().position(
            |tab| matches!(tab, WorkPanelTab::Preview { file_path: path, .. } if path == &file_path),
        );
        if let Some(index) = existing {
            if let Some(tab) = self.tabs.get_mut(index) {
                *tab = WorkPanelTab::Preview {
                    file_path,
                    line_target,
                };
            }
            self.active = Some(index);
        } else {
            self.tabs.push(WorkPanelTab::Preview {
                file_path,
                line_target,
            });
            self.active = self.tabs.len().checked_sub(1);
        }
        self.open = true;
        self
    }

    pub fn open_diff(mut self) -> Self {
        let existing = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, WorkPanelTab::Diff));
        if let Some(index) = existing {
            self.active = Some(index);
        } else {
            self.tabs.push(WorkPanelTab::Diff);
            self.active = self.tabs.len().checked_sub(1);
        }
        self.open = true;
        self
    }

    pub fn activate(self, index: usize) -> Self {
        if self.tabs.get(index).is_some() {
            Self {
                active: Some(index),
                ..self
            }
        } else {
            self
        }
    }

    pub fn close(self, index: usize) -> Self {
        if self.tabs.get(index).is_none() {
            return self;
        }
        let mut tabs = self.tabs;
        let _removed = tabs.remove(index);
        let open = if tabs.is_empty() { false } else { self.open };
        let active = match self.active {
            Some(active) if active == index => {
                if tabs.is_empty() {
                    None
                } else {
                    Some(index.min(tabs.len().saturating_sub(1)))
                }
            }
            Some(active) if active > index => Some(active.saturating_sub(1)),
            other => other,
        };
        Self { open, tabs, active }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkPanelModel {
    threads: BTreeMap<WorkPanelThreadKey, WorkPanelThreadState>,
}

impl WorkPanelModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn thread(&self, key: &WorkPanelThreadKey) -> WorkPanelThreadState {
        self.threads.get(key).cloned().unwrap_or_default()
    }

    pub fn set_thread(self, key: &WorkPanelThreadKey, state: WorkPanelThreadState) -> Self {
        let mut threads = self.threads;
        if state == WorkPanelThreadState::default() {
            threads.remove(key);
        } else {
            threads.insert(key.clone(), state);
        }
        Self { threads }
    }

    pub fn toggle(self, key: &WorkPanelThreadKey, has_project: bool) -> Self {
        if !has_project {
            return self;
        }
        let next = self.thread(key).toggled(true);
        self.set_thread(key, next)
    }

    pub fn set_open(self, key: &WorkPanelThreadKey, open: bool) -> Self {
        let next = self.thread(key).set_open(open);
        self.set_thread(key, next)
    }

    pub fn open_preview(
        self,
        key: &WorkPanelThreadKey,
        file_path: impl Into<String>,
        line_target: Option<u32>,
    ) -> Self {
        let next = self.thread(key).open_preview(file_path, line_target);
        self.set_thread(key, next)
    }

    pub fn open_diff(self, key: &WorkPanelThreadKey) -> Self {
        let next = self.thread(key).open_diff();
        self.set_thread(key, next)
    }

    pub fn activate(self, key: &WorkPanelThreadKey, index: usize) -> Self {
        let next = self.thread(key).activate(index);
        self.set_thread(key, next)
    }

    pub fn close(self, key: &WorkPanelThreadKey, index: usize) -> Self {
        let next = self.thread(key).close(index);
        self.set_thread(key, next)
    }

    pub fn tab_keys(&self) -> Vec<WorkPanelTabKey> {
        self.threads
            .values()
            .flat_map(|state| state.tabs.iter().map(WorkPanelTab::key))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkPanelPlacement {
    Hidden,
    Docked,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkPanelFrameView {
    pub placement: WorkPanelPlacement,
    pub width: i32,
    pub overlay_left: i32,
}

impl WorkPanelFrameView {
    pub const HIDDEN: Self = Self {
        placement: WorkPanelPlacement::Hidden,
        width: NO_WIDTH,
        overlay_left: NO_WIDTH,
    };

    pub fn for_window(open: bool, window_width: i32, sidebar_docked: bool) -> Self {
        if !open {
            return Self::HIDDEN;
        }
        if window_width <= WORK_PANEL_OVERLAY_MAX_WINDOW_WIDTH {
            let overlay_left = if sidebar_docked {
                -(SIDEBAR_WIDTH as i32)
            } else {
                NO_WIDTH
            };
            return Self {
                placement: WorkPanelPlacement::Overlay,
                width: overlay_width(window_width),
                overlay_left,
            };
        }
        let sidebar_width = if sidebar_docked {
            SIDEBAR_WIDTH as i32
        } else {
            NO_WIDTH
        };
        let room = window_width
            .saturating_sub(sidebar_width)
            .saturating_sub(WORK_PANEL_CHAT_MIN_WIDTH);
        let width = room.clamp(NO_WIDTH, WORK_PANEL_WIDTH);
        Self {
            placement: WorkPanelPlacement::Docked,
            width,
            overlay_left: NO_WIDTH,
        }
    }

    pub fn is_visible(self) -> bool {
        self.placement != WorkPanelPlacement::Hidden
    }
}

fn overlay_width(window_width: i32) -> i32 {
    if window_width < WORK_PANEL_NARROW_WINDOW_WIDTH {
        let scaled = percentage(window_width, WORK_PANEL_NARROW_PERCENT);
        scaled.min(WORK_PANEL_NARROW_MAX_WIDTH)
    } else {
        let scaled = percentage(window_width, WORK_PANEL_OVERLAY_PERCENT);
        scaled.clamp(WORK_PANEL_OVERLAY_MIN_WIDTH, WORK_PANEL_OVERLAY_MAX_WIDTH)
    }
}

fn percentage(value: i32, percent: i32) -> i32 {
    value
        .saturating_mul(percent)
        .saturating_add(PERCENT_ROUND_HALF)
        / PERCENT_SCALE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(thread_id: &str) -> WorkPanelThreadKey {
        WorkPanelThreadKey::new("env-1", thread_id)
    }

    #[test]
    fn b4_b5_e15_a1_toggle_needs_a_project_and_follows_the_open_state() {
        let model = WorkPanelModel::new();
        let closed = model.clone().toggle(&key("t1"), false);
        assert_eq!(closed, model);
        let opened = model.toggle(&key("t1"), true);
        assert!(opened.thread(&key("t1")).is_open());
        let hidden = opened.clone().toggle(&key("t1"), true);
        assert!(!hidden.thread(&key("t1")).is_open());
        let closed_again = hidden.toggle(&key("t1"), false);
        assert!(!closed_again.thread(&key("t1")).is_open());
    }

    #[test]
    fn b6_b7_b8_b10_a2_threads_keep_state_tabs_active_and_titles() {
        let model = WorkPanelModel::new()
            .open_preview(&key("t1"), "/work/src/main.rs", None)
            .open_preview(&key("t1"), "docs/readme.md", Some(4))
            .open_diff(&key("t1"));
        let state = model.thread(&key("t1"));
        assert!(state.is_open());
        assert_eq!(state.active_index(), Some(2));
        assert_eq!(state.tabs()[0].title(), "main.rs");
        assert_eq!(state.tabs()[1].title(), "readme.md");
        assert_eq!(state.tabs()[1].preview_line_target(), Some(4));
        assert_eq!(state.tabs()[2].title(), "File diff");
        let hidden = model.clone().set_open(&key("t1"), false);
        assert_eq!(hidden.thread(&key("t1")).tabs().len(), 3);
        assert_eq!(hidden.thread(&key("t1")).active_index(), Some(2));
        let second = hidden.thread(&key("t2"));
        assert!(!second.is_open());
        assert!(second.tabs().is_empty());
        let shown = hidden.set_open(&key("t1"), true);
        assert_eq!(shown.thread(&key("t1")).active_index(), Some(2));
    }

    #[test]
    fn b15_b16_b65_a2_repeat_preview_and_diff_keep_one_tab() {
        let model = WorkPanelModel::new()
            .open_preview(&key("t1"), "src/main.rs", None)
            .open_diff(&key("t1"))
            .open_preview(&key("t1"), "src/main.rs", Some(9))
            .open_diff(&key("t1"));
        let state = model.thread(&key("t1"));
        assert_eq!(state.tabs().len(), 2);
        assert_eq!(state.tabs()[0].preview_line_target(), Some(9));
        assert_eq!(state.active_index(), Some(1));
    }

    #[test]
    fn b11_b12_e17_a2_close_selects_neighbor_and_last_close_hides() {
        let model = WorkPanelModel::new()
            .open_preview(&key("t1"), "a.rs", None)
            .open_preview(&key("t1"), "b.rs", None)
            .open_preview(&key("t1"), "c.rs", None);
        let middle = model.clone().close(&key("t1"), 1);
        let state = middle.thread(&key("t1"));
        assert_eq!(state.tabs().len(), 2);
        assert_eq!(state.tabs()[0].title(), "a.rs");
        assert_eq!(state.tabs()[1].title(), "c.rs");
        assert_eq!(state.active_index(), Some(1));
        let last = model.clone().activate(&key("t1"), 2).close(&key("t1"), 2);
        assert_eq!(last.thread(&key("t1")).active_index(), Some(1));
        let first = model.activate(&key("t1"), 0).close(&key("t1"), 0);
        assert_eq!(first.thread(&key("t1")).tabs().len(), 2);
        assert_eq!(first.thread(&key("t1")).active_index(), Some(0));
        let mut single = WorkPanelModel::new().open_preview(&key("t1"), "a.rs", None);
        single = single.close(&key("t1"), 0);
        let empty = single.thread(&key("t1"));
        assert!(!empty.is_open());
        assert!(empty.tabs().is_empty());
        assert_eq!(empty.active_index(), None);
    }

    #[test]
    fn b52_a15_docked_width_gives_way_for_the_chat() {
        let wide = WorkPanelFrameView::for_window(true, 1600, true);
        assert_eq!(wide.placement, WorkPanelPlacement::Docked);
        assert_eq!(wide.width, 540);
        let narrow = WorkPanelFrameView::for_window(true, 1000, true);
        assert_eq!(narrow.placement, WorkPanelPlacement::Docked);
        assert_eq!(narrow.width, 384);
        let no_sidebar = WorkPanelFrameView::for_window(true, 1000, false);
        assert_eq!(no_sidebar.width, 540);
        let hidden = WorkPanelFrameView::for_window(false, 1600, true);
        assert_eq!(hidden.placement, WorkPanelPlacement::Hidden);
        assert!(!hidden.is_visible());
    }

    #[test]
    fn b53_a16_overlay_width_uses_the_window_width_ranges() {
        let at_950 = WorkPanelFrameView::for_window(true, 950, true);
        assert_eq!(at_950.placement, WorkPanelPlacement::Overlay);
        assert_eq!(at_950.width, 399);
        assert_eq!(at_950.overlay_left, -(SIDEBAR_WIDTH as i32));
        let at_759 = WorkPanelFrameView::for_window(true, 759, false);
        assert_eq!(at_759.placement, WorkPanelPlacement::Overlay);
        assert_eq!(at_759.width, 384);
        assert_eq!(at_759.overlay_left, 0);
        let at_980 = WorkPanelFrameView::for_window(true, 980, true);
        assert_eq!(at_980.placement, WorkPanelPlacement::Overlay);
        assert_eq!(at_980.width, 412);
        let at_400 = WorkPanelFrameView::for_window(true, 400, true);
        assert_eq!(at_400.placement, WorkPanelPlacement::Overlay);
        assert_eq!(at_400.width, 352);
        let at_981 = WorkPanelFrameView::for_window(true, 981, true);
        assert_eq!(at_981.placement, WorkPanelPlacement::Docked);
    }
}
