//! Pure work panel view model of spec 16 B1 to B13, B52, B53 and B67.

use std::collections::BTreeMap;
use std::fmt;

use crate::file_diff_model::FileDiffTab;
use crate::file_preview_model::{FilePreviewOutcome, FilePreviewTab};
use crate::file_preview_selection::PreviewPoint;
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

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkPanelTabKey {
    Preview(String),
    Diff,
}

impl fmt::Debug for WorkPanelTabKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preview(_) => formatter.write_str("Preview(<redacted>)"),
            Self::Diff => formatter.write_str("Diff"),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum WorkPanelTab {
    Preview {
        file_path: String,
        line_target: Option<u32>,
        preview: Box<FilePreviewTab>,
    },
    Diff(Box<FileDiffTab>),
}

impl fmt::Debug for WorkPanelTab {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preview {
                line_target,
                preview,
                ..
            } => formatter
                .debug_struct("Preview")
                .field("line_target", line_target)
                .field("preview", preview)
                .finish(),
            Self::Diff(diff) => formatter.debug_tuple("Diff").field(diff).finish(),
        }
    }
}

impl WorkPanelTab {
    pub fn preview(file_path: impl Into<String>) -> Self {
        Self::Preview {
            file_path: file_path.into(),
            line_target: None,
            preview: Box::default(),
        }
    }

    pub fn preview_at(file_path: impl Into<String>, line_target: Option<u32>) -> Self {
        Self::Preview {
            file_path: file_path.into(),
            line_target,
            preview: Box::new(FilePreviewTab::new(0, line_target.is_some())),
        }
    }

    pub fn diff() -> Self {
        Self::Diff(Box::default())
    }

    pub fn diff_file(file_path: impl Into<String>, folder: &str, read_number: u64) -> Self {
        let mut diff = FileDiffTab::default();
        diff.open_file(file_path.into(), folder, read_number);
        Self::Diff(Box::new(diff))
    }

    pub fn key(&self) -> WorkPanelTabKey {
        match self {
            Self::Preview { file_path, .. } => WorkPanelTabKey::Preview(file_path.clone()),
            Self::Diff(_) => WorkPanelTabKey::Diff,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::Preview { file_path, .. } => preview_title(file_path),
            Self::Diff(_) => work_panel_texts::DIFF_TAB_TITLE.to_string(),
        }
    }

    pub fn preview_line_target(&self) -> Option<u32> {
        match self {
            Self::Preview { line_target, .. } => *line_target,
            Self::Diff(_) => None,
        }
    }

    pub fn file_preview(&self) -> Option<&FilePreviewTab> {
        match self {
            Self::Preview { preview, .. } => Some(preview),
            Self::Diff(_) => None,
        }
    }

    pub fn file_preview_mut(&mut self) -> Option<&mut FilePreviewTab> {
        match self {
            Self::Preview { preview, .. } => Some(preview),
            Self::Diff(_) => None,
        }
    }

    pub fn file_diff(&self) -> Option<&FileDiffTab> {
        match self {
            Self::Diff(diff) => Some(diff),
            Self::Preview { .. } => None,
        }
    }

    pub fn file_diff_mut(&mut self) -> Option<&mut FileDiffTab> {
        match self {
            Self::Diff(diff) => Some(diff),
            Self::Preview { .. } => None,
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

    pub fn open_preview(self, file_path: impl Into<String>, line_target: Option<u32>) -> Self {
        self.open_preview_at(file_path, line_target, 1)
    }

    fn open_preview_at(
        mut self,
        file_path: impl Into<String>,
        line_target: Option<u32>,
        read_number: u64,
    ) -> Self {
        let file_path = file_path.into();
        let existing = self.tabs.iter().position(
            |tab| matches!(tab, WorkPanelTab::Preview { file_path: path, .. } if path == &file_path),
        );
        if let Some(index) = existing {
            if let Some(WorkPanelTab::Preview {
                line_target: target,
                preview,
                ..
            }) = self.tabs.get_mut(index)
            {
                if let Some(line_target) = line_target {
                    *target = Some(line_target);
                }
                preview.pending_scroll_to_line = line_target.is_some();
                preview.begin_read(read_number);
            }
            self.active = Some(index);
        } else {
            let pending_scroll = line_target.is_some();
            self.tabs.push(WorkPanelTab::Preview {
                file_path,
                line_target,
                preview: Box::new(FilePreviewTab::new(read_number, pending_scroll)),
            });
            self.active = self.tabs.len().checked_sub(1);
        }
        self.open = true;
        self
    }

    fn refresh_preview_read(mut self, read_number: u64) -> Self {
        if let Some(index) = self.active
            && let Some(WorkPanelTab::Preview { preview, .. }) = self.tabs.get_mut(index)
        {
            preview.pending_scroll_to_line = false;
            preview.begin_read(read_number);
        }
        self
    }

    pub fn open_diff(mut self) -> Self {
        let existing = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, WorkPanelTab::Diff(_)));
        if let Some(index) = existing {
            self.active = Some(index);
        } else {
            self.tabs.push(WorkPanelTab::diff());
            self.active = self.tabs.len().checked_sub(1);
        }
        self.open = true;
        self
    }

    pub fn activate(self, index: usize) -> Self {
        self.activate_at(index, 1)
    }

    fn activate_at(mut self, index: usize, read_number: u64) -> Self {
        if self.tabs.get(index).is_none() {
            return self;
        }
        let is_preview = matches!(self.tabs.get(index), Some(WorkPanelTab::Preview { .. }));
        self.active = Some(index);
        if is_preview && let Some(WorkPanelTab::Preview { preview, .. }) = self.tabs.get_mut(index)
        {
            preview.pending_scroll_to_line = false;
            preview.begin_read(read_number);
        }
        self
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

/// One read request issued for the active preview tab.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewReadRequest {
    pub file_path: String,
    pub read_number: u64,
}

/// Result of matching a preview reply to its tab.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewReplyApplied {
    pub thread_key: WorkPanelThreadKey,
    pub tab_key: WorkPanelTabKey,
    pub file_path: String,
    pub line_target: Option<u32>,
    pub pending_scroll: bool,
    pub has_text: bool,
    pub line_count: usize,
    pub wrap_on: bool,
}

/// Identity of one issued preview read, including its folder.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewReadTarget {
    pub thread_key: WorkPanelThreadKey,
    pub file_path: String,
    pub folder: Option<String>,
}

mod diff_ops;
pub use diff_ops::{DiffListSync, DiffReadRequest, DiffReadTarget, DiffReplyApplied};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkPanelModel {
    threads: BTreeMap<WorkPanelThreadKey, WorkPanelThreadState>,
    next_read_number: u64,
}

impl WorkPanelModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn thread(&self, key: &WorkPanelThreadKey) -> WorkPanelThreadState {
        self.threads.get(key).cloned().unwrap_or_default()
    }

    pub fn set_thread(self, key: &WorkPanelThreadKey, state: WorkPanelThreadState) -> Self {
        let next_read_number = self.next_read_number;
        let mut threads = self.threads;
        if state == WorkPanelThreadState::default() {
            threads.remove(key);
        } else {
            threads.insert(key.clone(), state);
        }
        Self {
            threads,
            next_read_number,
        }
    }

    fn take_read_number(mut self) -> (Self, u64) {
        let read_number = self.next_read_number.saturating_add(1);
        self.next_read_number = read_number;
        (self, read_number)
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
        let (model, read_number) = self.take_read_number();
        let next = model
            .thread(key)
            .open_preview_at(file_path, line_target, read_number);
        model.set_thread(key, next)
    }

    pub fn open_diff(self, key: &WorkPanelThreadKey) -> Self {
        let next = self.thread(key).open_diff();
        self.set_thread(key, next)
    }

    pub fn activate(self, key: &WorkPanelThreadKey, index: usize) -> Self {
        let (model, read_number) = self.take_read_number();
        let next = model.thread(key).activate_at(index, read_number);
        model.set_thread(key, next)
    }

    pub fn close(self, key: &WorkPanelThreadKey, index: usize) -> Self {
        let next = self.thread(key).close(index);
        self.set_thread(key, next)
    }

    pub fn refresh_active_preview(&self, key: &WorkPanelThreadKey) -> Self {
        let (model, read_number) = self.clone().take_read_number();
        let next = model.thread(key).refresh_preview_read(read_number);
        model.set_thread(key, next)
    }

    pub fn preview_read_path(&self, read_number: u64) -> Option<String> {
        self.preview_read_target(read_number)
            .map(|target| target.file_path)
    }

    pub fn preview_read_target(&self, read_number: u64) -> Option<PreviewReadTarget> {
        for (thread_key, state) in &self.threads {
            for tab in &state.tabs {
                let WorkPanelTab::Preview {
                    file_path, preview, ..
                } = tab
                else {
                    continue;
                };
                if preview.read_number == read_number {
                    return Some(PreviewReadTarget {
                        thread_key: thread_key.clone(),
                        file_path: file_path.clone(),
                        folder: preview.read_folder.clone(),
                    });
                }
            }
        }
        None
    }

    pub fn set_preview_read_folder(
        &mut self,
        key: &WorkPanelThreadKey,
        read_number: u64,
        folder: &str,
    ) {
        let Some(state) = self.threads.get_mut(key) else {
            return;
        };
        for tab in state.tabs.iter_mut() {
            if let WorkPanelTab::Preview { preview, .. } = tab
                && preview.read_number == read_number
            {
                preview.read_folder = Some(folder.to_string());
                break;
            }
        }
    }

    pub fn active_preview_read(&self, key: &WorkPanelThreadKey) -> Option<PreviewReadRequest> {
        let state = self.threads.get(key)?;
        let WorkPanelTab::Preview {
            file_path, preview, ..
        } = state.active_tab()?
        else {
            return None;
        };
        Some(PreviewReadRequest {
            file_path: file_path.clone(),
            read_number: preview.read_number,
        })
    }

    pub fn active_preview_line_target(&self, key: &WorkPanelThreadKey) -> Option<u32> {
        let state = self.threads.get(key)?;
        state.active_tab()?.preview_line_target()
    }

    fn active_preview(&self, key: &WorkPanelThreadKey) -> Option<&FilePreviewTab> {
        let state = self.threads.get(key)?;
        state.active_tab()?.file_preview()
    }

    fn active_preview_mut(&mut self, key: &WorkPanelThreadKey) -> Option<&mut FilePreviewTab> {
        let state = self.threads.get_mut(key)?;
        let index = state.active?;
        state.tabs.get_mut(index)?.file_preview_mut()
    }

    pub fn toggle_active_preview_wrap(&mut self, key: &WorkPanelThreadKey) {
        if let Some(preview) = self.active_preview_mut(key) {
            preview.toggle_wrap();
        }
    }

    pub fn mark_active_preview_copied(&mut self, key: &WorkPanelThreadKey) {
        if let Some(preview) = self.active_preview_mut(key) {
            preview.mark_copied();
        }
    }

    pub fn expire_active_preview_copied(&mut self, key: &WorkPanelThreadKey) -> bool {
        self.active_preview_mut(key)
            .is_some_and(FilePreviewTab::expire_copied)
    }

    pub fn active_preview_copy_text(&self, key: &WorkPanelThreadKey) -> Option<String> {
        self.active_preview(key)?.copy_text().map(str::to_string)
    }

    pub fn active_preview_selected_text(&self, key: &WorkPanelThreadKey) -> Option<String> {
        self.active_preview(key)?.selected_text()
    }

    pub fn active_preview_is_dragging(&self, key: &WorkPanelThreadKey) -> bool {
        self.active_preview(key)
            .is_some_and(|preview| preview.selection.is_dragging())
    }

    pub fn active_preview_wrap_and_lines(&self, key: &WorkPanelThreadKey) -> Option<(bool, usize)> {
        let preview = self.active_preview(key)?;
        let lines = preview.text.as_deref().map_or(0, |text| text.line_count());
        Some((preview.wrap_on, lines))
    }

    pub fn begin_active_preview_selection(
        &mut self,
        key: &WorkPanelThreadKey,
        point: PreviewPoint,
        click_count: usize,
        extend: bool,
    ) -> bool {
        self.active_preview_mut(key)
            .is_some_and(|preview| preview.begin_selection(point, click_count, extend))
    }

    pub fn drag_active_preview_selection(
        &mut self,
        key: &WorkPanelThreadKey,
        point: PreviewPoint,
    ) -> bool {
        self.active_preview_mut(key)
            .is_some_and(|preview| preview.drag_selection(point))
    }

    pub fn finish_active_preview_selection(&mut self, key: &WorkPanelThreadKey) -> bool {
        self.active_preview_mut(key)
            .is_some_and(FilePreviewTab::finish_selection)
    }

    pub fn finish_all_preview_drags(&mut self) -> bool {
        let mut changed = false;
        for state in self.threads.values_mut() {
            for tab in state.tabs.iter_mut() {
                if let WorkPanelTab::Preview { preview, .. } = tab
                    && preview.finish_selection()
                {
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn select_all_active_preview(&mut self, key: &WorkPanelThreadKey) -> bool {
        self.active_preview_mut(key)
            .is_some_and(FilePreviewTab::select_all)
    }

    pub fn set_active_preview_selection(
        &mut self,
        key: &WorkPanelThreadKey,
        anchor: PreviewPoint,
        head: PreviewPoint,
    ) -> bool {
        self.active_preview_mut(key)
            .is_some_and(|preview| preview.set_selection_range(anchor, head))
    }

    pub fn apply_preview_reply(
        self,
        read_number: u64,
        outcome: FilePreviewOutcome,
    ) -> (Self, Option<PreviewReplyApplied>) {
        let mut model = self;
        let mut outcome = Some(outcome);
        let mut applied = None;
        for (thread_key, state) in model.threads.iter_mut() {
            applied = apply_preview_to_thread(thread_key, state, read_number, &mut outcome);
            if applied.is_some() {
                break;
            }
        }
        (model, applied)
    }

    pub fn tab_keys(&self) -> Vec<WorkPanelTabKey> {
        self.threads
            .values()
            .flat_map(|state| state.tabs.iter().map(WorkPanelTab::key))
            .collect()
    }
}

fn apply_preview_to_thread(
    thread_key: &WorkPanelThreadKey,
    state: &mut WorkPanelThreadState,
    read_number: u64,
    outcome: &mut Option<FilePreviewOutcome>,
) -> Option<PreviewReplyApplied> {
    for tab in state.tabs.iter_mut() {
        let WorkPanelTab::Preview {
            file_path,
            line_target,
            preview,
        } = tab
        else {
            continue;
        };
        if preview.read_number != read_number {
            continue;
        }
        let outcome = outcome.take()?;
        if !preview.apply_reply(read_number, outcome) {
            return None;
        }
        let line_count = preview.text.as_ref().map_or(0, |text| text.line_count());
        let pending_scroll = preview.pending_scroll_to_line && preview.text.is_some();
        if preview.text.is_some() {
            preview.pending_scroll_to_line = false;
        }
        return Some(PreviewReplyApplied {
            thread_key: thread_key.clone(),
            tab_key: WorkPanelTabKey::Preview(file_path.clone()),
            file_path: file_path.clone(),
            line_target: *line_target,
            pending_scroll,
            has_text: preview.text.is_some(),
            line_count,
            wrap_on: preview.wrap_on,
        });
    }
    None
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
#[path = "work_panel_model_tests.rs"]
mod tests;
