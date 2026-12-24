//! Pure view model for the draft route, heading, top bar and composer place.

use std::collections::BTreeMap;

use crate::catalog_data::CatalogData;
use crate::local_state::Draft;
use crate::route_view::{Route, TopBarContent};
use crate::texts;
use crate::theme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftHeading {
    Project(String),
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftViewContent {
    pub draft_id: String,
    pub heading: DraftHeading,
    pub promoting: bool,
}

pub fn draft_content(
    draft_id: &str,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> Option<DraftViewContent> {
    let draft = drafts.get(draft_id)?;
    let heading = match project_title(catalog, &draft.project_id) {
        Some(title) => DraftHeading::Project(title),
        None => DraftHeading::Unavailable,
    };
    Some(DraftViewContent {
        draft_id: draft.draft_id.clone(),
        heading,
        promoting: draft.is_promoting() && draft.promotion_started_this_run,
    })
}

pub fn draft_route_missing(route: &Route, drafts: &BTreeMap<String, Draft>) -> bool {
    match route {
        Route::Draft { draft_id } => !drafts.contains_key(draft_id),
        Route::Home | Route::Thread { .. } | Route::Unknown => false,
    }
}

pub fn draft_top_bar(
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
    draft_id: &str,
) -> TopBarContent {
    let Some(draft) = drafts.get(draft_id) else {
        return TopBarContent::default();
    };
    TopBarContent {
        project_title: project_title(catalog, &draft.project_id),
        thread_title: Some(texts::DRAFT_NEW_THREAD_TEXT.to_string()),
    }
}

fn project_title(catalog: &CatalogData, project_id: &str) -> Option<String> {
    catalog
        .project(project_id)
        .map(|project| project.title.trim())
        .filter(|title| !title.is_empty())
        .map(str::to_string)
}

/// The upper edge of a draft composer in the area below the top bar. Spec 10 B70 to B72.
pub fn draft_composer_top(area_height: f32, window_height: f32, composer_height: f32) -> f32 {
    let base = if window_height <= theme::DRAFT_COMPOSER_MIN_WINDOW_HEIGHT {
        area_height - theme::DRAFT_COMPOSER_LOW_OFFSET
    } else {
        area_height * 0.5 - theme::DRAFT_COMPOSER_MIDDLE_OFFSET
    };
    let lower_edge_limit = (area_height - composer_height).max(0.0);
    base.min(lower_edge_limit).max(0.0)
}

/// Height of the draft composer block including its row and below-composer mode control.
pub fn draft_composer_block_height(
    composer_height: f32,
    has_provider_line: bool,
    has_send_row: bool,
    has_below_mode: bool,
) -> f32 {
    let mut height = composer_height;
    if has_provider_line {
        height += theme::CONTENT_GAP + theme::COMPOSER_STATUS_HEIGHT;
    }
    if has_send_row {
        height += theme::CONTENT_GAP + theme::COMPOSER_ROW_HEIGHT;
    }
    if has_below_mode {
        height += theme::CONTENT_GAP + theme::COMPOSER_ROW_HEIGHT;
    }
    height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_state::{LocalState, put_draft};
    use raktar_client::CatalogPhase;
    use std::sync::Arc;

    const PROJECT_ID: &str = "project-1";
    const DRAFT_ID: &str = "draft-1";
    const WINDOW_TOP_BAR: f32 = theme::TOP_BAR_HEIGHT;

    fn draft(id: &str, project_id: &str, text: &str) -> Draft {
        Draft {
            draft_id: id.to_string(),
            environment_id: "env-1".to_string(),
            project_id: project_id.to_string(),
            created_at_ms: 1,
            text: text.to_string(),
            configured_provider: None,
            model: None,
            permission_mode: None,
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        }
    }

    fn catalog(projects: Vec<(&str, &str)>) -> CatalogData {
        CatalogData {
            phase: CatalogPhase::Live,
            projects: Arc::new(
                projects
                    .into_iter()
                    .map(|(id, title)| crate::catalog_data::ProjectRow {
                        project_id: id.to_string(),
                        title: title.to_string(),
                        workspace_root: String::new(),
                        updated_at: None,
                    })
                    .collect(),
            ),
            threads: Arc::new(Vec::new()),
        }
    }

    #[test]
    fn b70_a17_composer_upper_edge_at_545_sits_80_above_middle() {
        let window_height = 545.0;
        let area_height = window_height - WINDOW_TOP_BAR;
        let upper = draft_composer_top(area_height, window_height, 54.0);
        assert_eq!(upper, area_height * 0.5 - 80.0);
    }

    #[test]
    fn b71_a17_composer_upper_edge_at_544_sits_192_above_lower_edge() {
        let window_height = 544.0;
        let area_height = window_height - WINDOW_TOP_BAR;
        let upper = draft_composer_top(area_height, window_height, 54.0);
        assert_eq!(upper, area_height - 192.0);
    }

    #[test]
    fn b72_a17_composer_grows_down_and_moves_up_at_lower_edge() {
        let area_height = 600.0;
        let window_height = 636.0;
        let base = draft_composer_top(area_height, window_height, 54.0);
        let grown = draft_composer_top(area_height, window_height, 154.0);
        assert_eq!(grown, base);
        let moved = draft_composer_top(area_height, window_height, 450.0);
        assert_eq!(moved + 450.0, area_height);
        let low = draft_composer_top(508.0, 544.0, 208.0);
        assert_eq!(low + 208.0, 508.0);
    }

    #[test]
    fn b72_a17_text_field_keeps_two_lines_and_caps_at_208() {
        let min_height = theme::TEXT_FIELD_MIN_LINES as f32 * theme::TEXT_FIELD_LINE_HEIGHT
            + 2.0 * theme::TEXT_FIELD_PADDING_Y
            + 2.0 * theme::TEXT_FIELD_BORDER_WIDTH;
        assert_eq!(min_height, 54.0);
        assert_eq!(theme::TEXT_FIELD_MAX_HEIGHT, 208.0);
        assert_eq!(
            draft_composer_top(508.0, 544.0, theme::TEXT_FIELD_MAX_HEIGHT) + 208.0,
            508.0
        );
    }

    #[test]
    fn b34_b3_draft_heading_names_project_and_top_bar_shows_new_thread() {
        let drafts = put_draft(LocalState::default(), draft(DRAFT_ID, PROJECT_ID, "hello")).drafts;
        let data = catalog(vec![(PROJECT_ID, " Harbor Notes ")]);
        let content = draft_content(DRAFT_ID, &data, &drafts).expect("draft content");
        assert_eq!(
            content.heading,
            DraftHeading::Project("Harbor Notes".to_string())
        );
        let top = draft_top_bar(&data, &drafts, DRAFT_ID);
        assert_eq!(top.project_title.as_deref(), Some("Harbor Notes"));
        assert_eq!(
            top.thread_title.as_deref(),
            Some(texts::DRAFT_NEW_THREAD_TEXT)
        );
    }

    #[test]
    fn b67_gone_project_keeps_draft_title_and_shows_plain_heading() {
        let drafts = put_draft(LocalState::default(), draft(DRAFT_ID, "gone", "hello")).drafts;
        let data = catalog(vec![(PROJECT_ID, "Harbor Notes")]);
        let content = draft_content(DRAFT_ID, &data, &drafts).expect("draft content");
        assert_eq!(content.heading, DraftHeading::Unavailable);
        let top = draft_top_bar(&data, &drafts, DRAFT_ID);
        assert_eq!(top.project_title, None);
        assert_eq!(
            top.thread_title.as_deref(),
            Some(texts::DRAFT_NEW_THREAD_TEXT)
        );
    }

    #[test]
    fn b79_draft_composer_block_height_adds_below_mode_row() {
        let base = draft_composer_block_height(54.0, false, true, false);
        let with_mode = draft_composer_block_height(54.0, false, true, true);
        assert_eq!(base, 54.0 + theme::CONTENT_GAP + theme::COMPOSER_ROW_HEIGHT);
        assert_eq!(
            with_mode,
            base + theme::CONTENT_GAP + theme::COMPOSER_ROW_HEIGHT
        );
    }

    #[test]
    fn e6_unknown_draft_id_is_missing() {
        let drafts = BTreeMap::new();
        let route = Route::Draft {
            draft_id: DRAFT_ID.to_string(),
        };
        assert!(draft_route_missing(&route, &drafts));
        assert!(draft_content(DRAFT_ID, &catalog(Vec::new()), &drafts).is_none());
        let mut drafts = BTreeMap::new();
        drafts.insert(DRAFT_ID.to_string(), draft(DRAFT_ID, PROJECT_ID, ""));
        assert!(!draft_route_missing(&route, &drafts));
    }
}
