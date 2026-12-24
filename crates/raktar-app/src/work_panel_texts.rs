//! Texts of the work panel screen of spec 16.

pub const PANEL_ARIA_LABEL: &str = "Work panel";
pub const TOGGLE_SHOW_LABEL: &str = "Show work panel";
pub const TOGGLE_HIDE_LABEL: &str = "Hide work panel";
pub const TOGGLE_SYMBOL: &str = "▤";
pub const TABS_LIST_ARIA_LABEL: &str = "Work panel tabs";
pub const EMPTY_STATE_TEXT: &str = "No tabs open";
pub const DIFF_TAB_TITLE: &str = "File diff";
pub const TAB_CLOSE_SYMBOL: &str = "×";
const TAB_CLOSE_LABEL_PREFIX: &str = "Close ";

pub const fn toggle_label(open: bool) -> &'static str {
    if open {
        TOGGLE_HIDE_LABEL
    } else {
        TOGGLE_SHOW_LABEL
    }
}

pub fn tooltip_text(label: &str, shortcut: &str) -> String {
    format!("{label} ({shortcut})")
}

pub fn close_tab_label(title: &str) -> String {
    format!("{TAB_CLOSE_LABEL_PREFIX}{title}")
}
