//! User-facing text and identifiers for settings search.

pub const SEARCH_FIELD_LABEL: &str = "Search settings";
pub const SEARCH_TRIGGER_LABEL: &str = "Search settings";
pub const SEARCH_RESULTS_LABEL: &str = "Search results";
pub const SEARCH_OVERLAY_LABEL: &str = "Search settings";
pub const NO_MATCH_MESSAGE: &str = "No settings match";
pub const SEARCH_ICON: &str = "⌕";
pub const SEARCH_BOX_ID: &str = "settings-search-box";
pub const SEARCH_TRIGGER_ID: &str = "settings-search-trigger";
pub const SEARCH_OVERLAY_ID: &str = "settings-search-overlay";
pub const SEARCH_RESULTS_ID: &str = "settings-search-results";
pub const SEARCH_EMPTY_ID: &str = "settings-search-empty";
pub const SEARCH_RESULT_PREFIX: &str = "settings-search-result-";

/// Build the element identifier for one search result row.
pub fn result_element_id(row_id: &str) -> String {
    format!("{SEARCH_RESULT_PREFIX}{row_id}")
}

/// Build the screen-reader label for one search result row.
pub fn result_aria_label(name: &str, page_title: &str, description: &str) -> String {
    format!("{name}, {page_title}. {description}")
}
