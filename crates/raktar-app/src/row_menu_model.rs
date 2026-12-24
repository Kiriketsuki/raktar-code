//! Pure model for the sidebar thread row context menu of spec 09 B19, B24, B48, B73 and B74.

use raktar_client::CatalogPhase;

use crate::catalog_data::CatalogData;
use crate::shortcuts::Platform;
use crate::thread_actions_texts::{MENU_DELETE_LABEL, MENU_RENAME_LABEL, NO_OPERATE_SCOPE_REASON};

pub const ROW_MENU_RENAME_INDEX: usize = 0;
pub const ROW_MENU_DELETE_INDEX: usize = 1;
pub const ROW_MENU_EDGE_MARGIN: f32 = 8.0;
pub const ROW_MENU_ESTIMATED_ROW_HEIGHT: f32 = 34.0;
pub const ROW_MENU_DISABLED_EXTRA_HEIGHT: f32 = 36.0;
pub const ROW_MENU_PADDING_Y: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowMenuAction {
    Rename,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowMenuEntrySpec {
    pub label: &'static str,
    pub enabled: bool,
    pub destructive: bool,
    pub disabled_reason: Option<&'static str>,
    pub action: RowMenuAction,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuRect {
    pub left: f32,
    pub top: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenRowMenu {
    pub thread_id: String,
    pub left: f32,
    pub top: f32,
    pub opened_by_keyboard: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowMenuState {
    open: Option<OpenRowMenu>,
}

/// Build the Slice 1 row menu entries: Rename and Delete only (spec 09 B74, B48, E16).
pub fn row_menu_entries(can_operate: bool) -> Vec<RowMenuEntrySpec> {
    let reason = (!can_operate).then_some(NO_OPERATE_SCOPE_REASON);
    vec![
        RowMenuEntrySpec {
            label: MENU_RENAME_LABEL,
            enabled: can_operate,
            destructive: false,
            disabled_reason: reason,
            action: RowMenuAction::Rename,
        },
        RowMenuEntrySpec {
            label: MENU_DELETE_LABEL,
            enabled: can_operate,
            destructive: true,
            disabled_reason: reason,
            action: RowMenuAction::Delete,
        },
    ]
}

/// Estimated pixel height of the row menu for viewport clamping.
pub fn estimated_menu_height(can_operate: bool) -> f32 {
    let entries = row_menu_entries(can_operate);
    let per_row = if can_operate {
        ROW_MENU_ESTIMATED_ROW_HEIGHT
    } else {
        ROW_MENU_ESTIMATED_ROW_HEIGHT + ROW_MENU_DISABLED_EXTRA_HEIGHT
    };
    entries.len() as f32 * per_row + ROW_MENU_PADDING_Y
}

/// Clamp the menu anchor so the menu stays inside the window bounds.
pub fn clamp_menu_position(
    anchor_x: f32,
    anchor_y: f32,
    menu_width: f32,
    menu_height: f32,
    viewport_width: f32,
    viewport_height: f32,
    margin: f32,
) -> MenuRect {
    let max_left = (viewport_width - menu_width - margin).max(margin.min(viewport_width));
    let max_top = (viewport_height - menu_height - margin).max(margin.min(viewport_height));
    let min_left = margin.min(max_left).max(0.0);
    let min_top = margin.min(max_top).max(0.0);
    MenuRect {
        left: anchor_x.clamp(min_left, max_left.max(0.0)),
        top: anchor_y.clamp(min_top, max_top.max(0.0)),
    }
}

/// Decide whether a key press opens the row menu on a focused row (spec 09 B73).
pub fn is_row_menu_key(
    key: &str,
    shift: bool,
    control: bool,
    alt: bool,
    platform_mod: bool,
    function: bool,
    platform: Platform,
) -> bool {
    if platform == Platform::MacOs {
        return false;
    }
    if control || alt || platform_mod || function {
        return false;
    }
    let lowered = key.to_ascii_lowercase();
    if !shift && matches!(lowered.as_str(), "contextmenu" | "menu" | "apps") {
        return true;
    }
    shift && lowered == "f10"
}

/// Decide whether a key press starts inline rename on a focused row (spec 09 B19).
pub fn is_row_rename_key(
    key: &str,
    shift: bool,
    control: bool,
    alt: bool,
    platform_mod: bool,
    function: bool,
) -> bool {
    !shift && !control && !alt && !platform_mod && !function && key.eq_ignore_ascii_case("f2")
}

impl RowMenuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open_menu(&self) -> Option<&OpenRowMenu> {
        self.open.as_ref()
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(
        self,
        thread_id: impl Into<String>,
        rect: MenuRect,
        opened_by_keyboard: bool,
    ) -> Self {
        Self {
            open: Some(OpenRowMenu {
                thread_id: thread_id.into(),
                left: rect.left,
                top: rect.top,
                opened_by_keyboard,
            }),
        }
    }

    pub fn close(self) -> Self {
        Self { open: None }
    }

    /// Close the menu when the environment identity changes (spec 14 B161).
    pub fn on_environment_changed(self) -> (Self, bool) {
        let was_open = self.open.is_some();
        (Self { open: None }, was_open)
    }

    /// Close the menu if its target row left a live catalog or was retired.
    pub fn on_catalog_changed(self, catalog: &CatalogData) -> (Self, bool) {
        if catalog.phase != CatalogPhase::Live {
            return (self, false);
        }
        let Some(open) = self.open.as_ref() else {
            return (self, false);
        };
        let active = catalog
            .thread(&open.thread_id)
            .is_some_and(|row| !row.retired);
        if !active {
            return (Self { open: None }, true);
        }
        (self, false)
    }

    /// Resolve a selected menu index into `(thread_id, action)`.
    pub fn take_selection(
        self,
        index: usize,
        can_operate: bool,
    ) -> (Self, Option<(String, RowMenuAction)>) {
        let Some(open) = self.open else {
            return (Self { open: None }, None);
        };
        let entries = row_menu_entries(can_operate);
        let action = entries
            .get(index)
            .filter(|entry| entry.enabled)
            .map(|entry| entry.action);
        match action {
            Some(action) => (Self { open: None }, Some((open.thread_id, action))),
            None => (Self { open: Some(open) }, None),
        }
    }
}

#[cfg(test)]
#[path = "row_menu_model_tests.rs"]
mod tests;
