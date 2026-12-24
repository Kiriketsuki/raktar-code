//! Pure draft rows model of spec 09 B66 to B69, A35.

use std::collections::BTreeMap;
use std::fmt;

use raktar_client::CatalogPhase;

use crate::catalog_data::CatalogData;
use crate::draft_rows_texts;
use crate::local_state::{Draft, debug_text_len};

pub const DRAFT_ROW_TEXT_MAX_CHARS: usize = 100;

#[derive(Clone, PartialEq, Eq)]
pub struct DraftRow {
    pub draft_id: String,
    pub project_name: String,
    pub first_line: String,
    pub selected: bool,
    pub screen_reader_name: String,
}

impl fmt::Debug for DraftRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DraftRow")
            .field("draft_id", &self.draft_id)
            .field("project_name", &self.project_name)
            .field("first_line_len", &debug_text_len(&self.first_line))
            .field("selected", &self.selected)
            .field(
                "screen_reader_name_len",
                &debug_text_len(&self.screen_reader_name),
            )
            .finish()
    }
}

pub struct DraftRowsInput<'a> {
    pub drafts: &'a BTreeMap<String, Draft>,
    pub catalog: &'a CatalogData,
    pub environment_id: Option<&'a str>,
    pub open_draft_id: Option<&'a str>,
    pub open_draft_text: Option<&'a str>,
}

pub fn build_draft_rows(input: DraftRowsInput<'_>) -> Vec<DraftRow> {
    if input.catalog.phase == CatalogPhase::Empty {
        return Vec::new();
    }
    let Some(environment_id) = input.environment_id else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, DraftRow)> = input
        .drafts
        .values()
        .filter(|draft| draft.environment_id == environment_id)
        .filter(|draft| !draft.is_promoting())
        .filter_map(|draft| build_row(&input, draft).map(|row| (draft.created_at_ms, row)))
        .collect();
    rows.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.draft_id.cmp(&left.1.draft_id))
    });
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The text snapshot of the open draft. Spec 09 B68.
pub fn next_open_draft_text(
    bound_draft_id: Option<&str>,
    route_draft_id: Option<&str>,
    drafts: &BTreeMap<String, Draft>,
    current_text: Option<&str>,
) -> Option<String> {
    if route_draft_id == bound_draft_id {
        return current_text.map(str::to_string);
    }
    route_draft_id
        .and_then(|draft_id| drafts.get(draft_id))
        .map(|draft| draft.text.clone())
}

fn build_row(input: &DraftRowsInput<'_>, draft: &Draft) -> Option<DraftRow> {
    let project_name = project_name(input.catalog, &draft.project_id)?;
    let first_line = first_line(input, draft)?;
    let selected = input.open_draft_id == Some(draft.draft_id.as_str());
    let screen_reader_name =
        draft_rows_texts::draft_row_screen_reader_name(&first_line, &project_name);
    Some(DraftRow {
        draft_id: draft.draft_id.clone(),
        project_name,
        first_line,
        selected,
        screen_reader_name,
    })
}

fn project_name(catalog: &CatalogData, project_id: &str) -> Option<String> {
    let title = catalog.project(project_id)?.title.trim();
    if title.is_empty() {
        return None;
    }
    Some(title.to_string())
}

fn first_line(input: &DraftRowsInput<'_>, draft: &Draft) -> Option<String> {
    let text = if input.open_draft_id == Some(draft.draft_id.as_str()) {
        input.open_draft_text.unwrap_or("")
    } else {
        draft.text.as_str()
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let line = trimmed.lines().next().unwrap_or("");
    if line.is_empty() {
        return None;
    }
    Some(cut_line(line))
}

fn cut_line(line: &str) -> String {
    let mut characters = line.chars();
    let cut: String = characters.by_ref().take(DRAFT_ROW_TEXT_MAX_CHARS).collect();
    if characters.next().is_some() {
        format!("{cut}{}", draft_rows_texts::DRAFT_ROW_ELLIPSIS)
    } else {
        cut
    }
}

#[cfg(test)]
#[path = "draft_rows_model_tests.rs"]
mod tests;
