//! One-file diff operations on the work panel model. Spec 16 B34 to B37, B65, B66.

use crate::file_diff_model::{DiffLayout, FileDiffOutcome, FileDiffTab};

use super::{WorkPanelModel, WorkPanelTab, WorkPanelThreadKey, WorkPanelThreadState};

/// One read request issued for the active diff tab.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffReadRequest {
    pub request_path: String,
    pub ignore_white_space: bool,
    pub read_number: u64,
}

/// Identity of one issued diff read, including its folder.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffReadTarget {
    pub thread_key: WorkPanelThreadKey,
    pub folder: Option<String>,
}

/// Result of matching a diff reply to its tab.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffReplyApplied {
    pub thread_key: WorkPanelThreadKey,
    pub layout: DiffLayout,
    pub wrap_on: bool,
    pub row_count: usize,
}

/// List sync facts returned after a diff layout or wrap toggle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DiffListSync {
    pub layout: DiffLayout,
    pub wrap_on: bool,
    pub row_count: usize,
    pub read_number: u64,
}

impl WorkPanelThreadState {
    pub(super) fn open_diff_file_at(
        mut self,
        file_path: impl Into<String>,
        folder: &str,
        read_number: u64,
    ) -> Self {
        let file_path = file_path.into();
        let existing = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, WorkPanelTab::Diff(_)));
        if let Some(index) = existing {
            if let Some(WorkPanelTab::Diff(diff)) = self.tabs.get_mut(index) {
                diff.open_file(file_path, folder, read_number);
            }
            self.active = Some(index);
        } else {
            self.tabs
                .push(WorkPanelTab::diff_file(file_path, folder, read_number));
            self.active = self.tabs.len().checked_sub(1);
        }
        self.open = true;
        self
    }
}

impl WorkPanelModel {
    pub fn open_diff_file(
        self,
        key: &WorkPanelThreadKey,
        file_path: impl Into<String>,
        folder: &str,
    ) -> Self {
        let (model, read_number) = self.take_read_number();
        let next = model
            .thread(key)
            .open_diff_file_at(file_path, folder, read_number);
        model.set_thread(key, next)
    }

    pub fn active_diff_read(&self, key: &WorkPanelThreadKey) -> Option<DiffReadRequest> {
        let diff = self.threads.get(key)?.active_tab()?.file_diff()?;
        Some(DiffReadRequest {
            request_path: diff.request_path.clone(),
            ignore_white_space: diff.ignore_white_space,
            read_number: diff.read_number,
        })
    }

    pub fn diff_read_target(&self, read_number: u64) -> Option<DiffReadTarget> {
        for (thread_key, state) in &self.threads {
            for tab in &state.tabs {
                let Some(diff) = tab.file_diff() else {
                    continue;
                };
                if diff.read_number == read_number {
                    return Some(DiffReadTarget {
                        thread_key: thread_key.clone(),
                        folder: diff.read_folder.clone(),
                    });
                }
            }
        }
        None
    }

    pub fn set_diff_read_folder(
        &mut self,
        key: &WorkPanelThreadKey,
        read_number: u64,
        folder: &str,
    ) {
        let Some(state) = self.threads.get_mut(key) else {
            return;
        };
        for tab in state.tabs.iter_mut() {
            if let Some(diff) = tab.file_diff_mut()
                && diff.read_number == read_number
            {
                diff.read_folder = Some(folder.to_string());
                break;
            }
        }
    }

    pub fn apply_diff_reply(
        self,
        read_number: u64,
        outcome: FileDiffOutcome,
    ) -> (Self, Option<DiffReplyApplied>) {
        let mut model = self;
        let mut outcome = Some(outcome);
        let mut applied = None;
        for (thread_key, state) in model.threads.iter_mut() {
            applied = apply_diff_to_thread(thread_key, state, read_number, &mut outcome);
            if applied.is_some() {
                break;
            }
        }
        (model, applied)
    }

    pub fn toggle_active_diff_layout(&mut self, key: &WorkPanelThreadKey) -> Option<DiffListSync> {
        let diff = self.active_diff_mut(key)?;
        diff.toggle_layout();
        Some(diff_list_sync(diff))
    }

    pub fn toggle_active_diff_wrap(&mut self, key: &WorkPanelThreadKey) -> Option<DiffListSync> {
        let diff = self.active_diff_mut(key)?;
        diff.toggle_wrap();
        Some(diff_list_sync(diff))
    }

    pub fn toggle_active_diff_whitespace(
        self,
        key: &WorkPanelThreadKey,
    ) -> (Self, Option<DiffReadRequest>) {
        let (mut model, read_number) = self.take_read_number();
        let request = model.active_diff_mut(key).map(|diff| {
            diff.begin_whitespace_toggle(read_number);
            DiffReadRequest {
                request_path: diff.request_path.clone(),
                ignore_white_space: diff.ignore_white_space,
                read_number: diff.read_number,
            }
        });
        (model, request)
    }

    pub fn toggle_active_diff_body(&mut self, key: &WorkPanelThreadKey) {
        if let Some(diff) = self.active_diff_mut(key) {
            diff.toggle_body();
        }
    }

    pub fn active_diff_copy_path(
        &self,
        key: &WorkPanelThreadKey,
        environment_os: Option<&str>,
    ) -> Option<String> {
        self.threads
            .get(key)?
            .active_tab()?
            .file_diff()?
            .copy_path(environment_os)
    }

    pub fn mark_active_diff_copied(&mut self, key: &WorkPanelThreadKey) {
        if let Some(diff) = self.active_diff_mut(key) {
            diff.mark_copied();
        }
    }

    pub fn expire_active_diff_copied(&mut self, key: &WorkPanelThreadKey) -> bool {
        let Some(state) = self.threads.get_mut(key) else {
            return false;
        };
        state
            .tabs
            .iter_mut()
            .find_map(WorkPanelTab::file_diff_mut)
            .is_some_and(FileDiffTab::expire_copied)
    }

    fn active_diff_mut(&mut self, key: &WorkPanelThreadKey) -> Option<&mut FileDiffTab> {
        let state = self.threads.get_mut(key)?;
        let index = state.active?;
        state.tabs.get_mut(index)?.file_diff_mut()
    }
}

fn diff_list_sync(diff: &FileDiffTab) -> DiffListSync {
    DiffListSync {
        layout: diff.layout,
        wrap_on: diff.wrap_on,
        row_count: diff.row_count(),
        read_number: diff.read_number,
    }
}

fn apply_diff_to_thread(
    thread_key: &WorkPanelThreadKey,
    state: &mut WorkPanelThreadState,
    read_number: u64,
    outcome: &mut Option<FileDiffOutcome>,
) -> Option<DiffReplyApplied> {
    for tab in state.tabs.iter_mut() {
        let Some(diff) = tab.file_diff_mut() else {
            continue;
        };
        if diff.read_number != read_number {
            continue;
        }
        let outcome = outcome.take()?;
        if !diff.apply_reply(read_number, outcome) {
            return None;
        }
        return Some(DiffReplyApplied {
            thread_key: thread_key.clone(),
            layout: diff.layout,
            wrap_on: diff.wrap_on,
            row_count: diff.row_count(),
        });
    }
    None
}
