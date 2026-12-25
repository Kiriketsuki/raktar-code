//! Pure settings search model and row scroll calculation of spec 15 B5, B6, E7 and A2.

use crate::settings_model::{SettingsPageId, available_pages};

pub const ROW_SCROLL_EPSILON: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingEntry {
    pub row_id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSearchEntries {
    pub page: SettingsPageId,
    pub page_title: &'static str,
    pub settings: &'static [SettingEntry],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchResult {
    pub page: SettingsPageId,
    pub page_title: &'static str,
    pub row_id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOutcome {
    Inactive,
    Matches(Vec<SearchResult>),
    NoMatch,
}

pub fn page_entries(page: SettingsPageId) -> &'static [SettingEntry] {
    match page {
        SettingsPageId::BasicPreferences => crate::settings_basic_page::SEARCH_ENTRIES,
        SettingsPageId::LookSettings => crate::settings_look_page::SEARCH_ENTRIES,
        SettingsPageId::ComposerPreferences => crate::settings_composer_page::SEARCH_ENTRIES,
        SettingsPageId::KeyboardBindings => crate::keyboard_bindings_page::SEARCH_ENTRIES,
        SettingsPageId::Providers => crate::providers_page::SEARCH_ENTRIES,
    }
}

pub fn searchable_pages() -> Vec<PageSearchEntries> {
    available_pages()
        .iter()
        .map(|def| PageSearchEntries {
            page: def.id,
            page_title: def.title,
            settings: page_entries(def.id),
        })
        .collect()
}

pub fn has_search_text(query: &str) -> bool {
    !query.is_empty()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchPartsInput {
    pub previous_narrow: Option<bool>,
    pub narrow: bool,
    pub has_text: bool,
    pub overlay_open: bool,
    pub part_above_settings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchPartsPlan {
    pub overlay_open: bool,
    pub panel_part: bool,
    pub query_part: bool,
}

/// Decide whether the narrow search overlay and search open-parts entries stay active.
pub fn resolve_search_parts(input: SearchPartsInput) -> SearchPartsPlan {
    let overlay_open = if !input.narrow {
        false
    } else if input.previous_narrow == Some(false)
        && input.has_text
        && !input.overlay_open
        && !input.part_above_settings
    {
        true
    } else {
        input.overlay_open
    };
    let panel_part = input.narrow && overlay_open;
    let query_part = input.has_text && (!input.narrow || overlay_open);
    SearchPartsPlan {
        overlay_open,
        panel_part,
        query_part,
    }
}

pub fn search_settings(pages: &[PageSearchEntries], query: &str) -> SearchOutcome {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return SearchOutcome::Inactive;
    }
    let needle = trimmed.to_lowercase();
    let mut results = Vec::new();
    for page in pages {
        let title_matches = page.page_title.to_lowercase().contains(&needle);
        for setting in page.settings {
            if title_matches || setting_matches(*setting, &needle) {
                results.push(SearchResult {
                    page: page.page,
                    page_title: page.page_title,
                    row_id: setting.row_id,
                    name: setting.name,
                    description: setting.description,
                });
            }
        }
    }
    if results.is_empty() {
        SearchOutcome::NoMatch
    } else {
        SearchOutcome::Matches(results)
    }
}

pub fn search_available_settings(query: &str) -> SearchOutcome {
    search_settings(&searchable_pages(), query)
}

pub fn scroll_offset_for_row(
    viewport_top: f32,
    viewport_height: f32,
    current_scroll: f32,
    max_scroll: f32,
    row_top: f32,
    row_height: f32,
    top_inset: f32,
) -> Option<f32> {
    if !inputs_are_finite(
        viewport_top,
        viewport_height,
        current_scroll,
        max_scroll,
        row_top,
        row_height,
        top_inset,
    ) || viewport_height <= 0.0
        || max_scroll <= 0.0
    {
        return None;
    }
    let current = current_scroll.max(0.0);
    let max = max_scroll.max(0.0);
    let clamped_height = row_height.max(0.0);
    let viewport_bottom = viewport_top + viewport_height;
    let row_bottom = row_top + clamped_height;
    if row_top >= viewport_top - ROW_SCROLL_EPSILON
        && row_bottom <= viewport_bottom + ROW_SCROLL_EPSILON
    {
        return None;
    }
    let row_content_y = (row_top - viewport_top) + current;
    let target = if row_content_y + clamped_height <= viewport_height {
        0.0
    } else {
        (row_content_y - top_inset.max(0.0)).clamp(0.0, max)
    };
    if (target - current).abs() <= ROW_SCROLL_EPSILON {
        None
    } else {
        Some(target)
    }
}

fn setting_matches(setting: SettingEntry, needle: &str) -> bool {
    setting.name.to_lowercase().contains(needle)
        || setting.description.to_lowercase().contains(needle)
}

fn inputs_are_finite(
    viewport_top: f32,
    viewport_height: f32,
    current_scroll: f32,
    max_scroll: f32,
    row_top: f32,
    row_height: f32,
    top_inset: f32,
) -> bool {
    viewport_top.is_finite()
        && viewport_height.is_finite()
        && current_scroll.is_finite()
        && max_scroll.is_finite()
        && row_top.is_finite()
        && row_height.is_finite()
        && top_inset.is_finite()
}
