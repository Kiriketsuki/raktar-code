use std::collections::BTreeMap;
use std::sync::Arc;

use raktar_client::CatalogPhase;

use super::*;
use crate::catalog_data::{CatalogData, ProjectRow};
use crate::local_state::PromotionTarget;

const ENV: &str = "env-1";

fn draft(id: &str, env: &str, project: &str, created: i64, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: env.to_string(),
        project_id: project.to_string(),
        created_at_ms: created,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn drafts(items: Vec<Draft>) -> BTreeMap<String, Draft> {
    items
        .into_iter()
        .map(|item| (item.draft_id.clone(), item))
        .collect()
}

fn catalog(phase: CatalogPhase, projects: &[(&str, &str)]) -> CatalogData {
    CatalogData {
        phase,
        projects: Arc::new(
            projects
                .iter()
                .map(|(id, title)| ProjectRow {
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

fn rows<'a>(
    drafts: &'a BTreeMap<String, Draft>,
    catalog: &'a CatalogData,
    open_draft_id: Option<&'a str>,
    open_draft_text: Option<&'a str>,
) -> Vec<DraftRow> {
    build_draft_rows(DraftRowsInput {
        drafts,
        catalog,
        environment_id: Some(ENV),
        open_draft_id,
        open_draft_text,
    })
}

#[test]
fn b66_a35_draft_rows_sort_newest_created_first_then_greater_id() {
    let drafts = drafts(vec![
        draft("draft-old", ENV, "p1", 10, "Old"),
        draft("draft-a", ENV, "p1", 30, "New A"),
        draft("draft-b", ENV, "p1", 30, "New B"),
    ]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let result = rows(&drafts, &catalog, None, None);
    let ids: Vec<&str> = result.iter().map(|row| row.draft_id.as_str()).collect();
    assert_eq!(ids, ["draft-b", "draft-a", "draft-old"]);
}

#[test]
fn b66_draft_rows_skip_blank_and_promoting_drafts() {
    let mut promoting = draft("promoting", ENV, "p1", 30, "In flight");
    promoting.promotion_target = Some(PromotionTarget {
        environment_id: ENV.to_string(),
        thread_id: "thread-1".to_string(),
    });
    let drafts = drafts(vec![
        draft("blank", ENV, "p1", 40, "  \n\t "),
        promoting,
        draft("shown", ENV, "p1", 10, "First line"),
    ]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let result = rows(&drafts, &catalog, None, None);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].draft_id, "shown");
    assert_eq!(result[0].first_line, "First line");
}

#[test]
fn b66_draft_rows_skip_other_environment_and_unknown_project() {
    let map = drafts(vec![
        draft("other-env", "env-2", "p1", 40, "Elsewhere"),
        draft("missing-project", ENV, "gone", 30, "No project"),
        draft("shown", ENV, "p1", 20, "Here"),
    ]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let result = rows(&map, &catalog, None, None);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].draft_id, "shown");
    assert_eq!(map.len(), 3);
}

#[test]
fn b66_a35_no_draft_rows_before_catalog_has_a_snapshot() {
    let map = drafts(vec![draft("d1", ENV, "p1", 10, "Hello")]);
    let empty = catalog(CatalogPhase::Empty, &[("p1", "Work")]);
    assert!(rows(&map, &empty, None, None).is_empty());
    let held = catalog(CatalogPhase::Held, &[("p1", "Work")]);
    assert_eq!(rows(&map, &held, None, None).len(), 1);
    let live = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    assert_eq!(rows(&map, &live, None, None).len(), 1);
    let no_environment = build_draft_rows(DraftRowsInput {
        drafts: &map,
        catalog: &live,
        environment_id: None,
        open_draft_id: None,
        open_draft_text: None,
    });
    assert!(no_environment.is_empty());
}

#[test]
fn b67_a35_draft_row_trims_then_takes_first_line_and_cuts_long_text() {
    let map = drafts(vec![draft(
        "d1",
        ENV,
        "p1",
        10,
        "  \n  First line here\nSecond line  \n ",
    )]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let result = rows(&map, &catalog, None, None);
    assert_eq!(result[0].first_line, "First line here");
    let long = "a".repeat(DRAFT_ROW_TEXT_MAX_CHARS + 20);
    let long_map = drafts(vec![draft("long", ENV, "p1", 10, &long)]);
    let result = rows(&long_map, &catalog, None, None);
    let expected = format!(
        "{}{}",
        "a".repeat(DRAFT_ROW_TEXT_MAX_CHARS),
        crate::draft_rows_texts::DRAFT_ROW_ELLIPSIS
    );
    assert_eq!(result[0].first_line, expected);
    let exact = "b".repeat(DRAFT_ROW_TEXT_MAX_CHARS);
    let exact_map = drafts(vec![draft("exact", ENV, "p1", 10, &exact)]);
    let result = rows(&exact_map, &catalog, None, None);
    assert_eq!(result[0].first_line, exact);
    let multibyte = "é".repeat(DRAFT_ROW_TEXT_MAX_CHARS + 2);
    let multibyte_map = drafts(vec![draft("many", ENV, "p1", 10, &multibyte)]);
    let result = rows(&multibyte_map, &catalog, None, None);
    let chars = result[0].first_line.chars().count();
    assert_eq!(
        chars,
        DRAFT_ROW_TEXT_MAX_CHARS + crate::draft_rows_texts::DRAFT_ROW_ELLIPSIS.chars().count()
    );
}

#[test]
fn b67_a35_draft_row_shows_project_name_and_screen_reader_name() {
    let map = drafts(vec![draft("d1", ENV, "p1", 10, "Hello there")]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", " Harbor Notes ")]);
    let result = rows(&map, &catalog, None, None);
    assert_eq!(result[0].project_name, "Harbor Notes");
    assert_eq!(
        result[0].screen_reader_name,
        "Draft, Hello there, Harbor Notes"
    );
    assert!(!result[0].selected);
}

#[test]
fn b68_a35_open_draft_keeps_text_from_open_until_the_person_leaves() {
    let map = drafts(vec![
        draft("open", ENV, "p1", 20, "Edited text"),
        draft("other", ENV, "p1", 10, "Other text"),
    ]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let open = rows(&map, &catalog, Some("open"), Some("Old text"));
    assert_eq!(open.len(), 2);
    assert_eq!(open[0].draft_id, "open");
    assert_eq!(open[0].first_line, "Old text");
    assert!(open[0].selected);
    assert!(!open[1].selected);
    let left = rows(&map, &catalog, None, None);
    assert_eq!(left[0].first_line, "Edited text");
    assert!(!left[0].selected);
}

#[test]
fn b68_a35_draft_empty_at_open_has_no_row_while_open() {
    let map = drafts(vec![draft("open", ENV, "p1", 20, "Typed after open")]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let open = rows(&map, &catalog, Some("open"), Some(""));
    assert!(open.is_empty());
    let open_without_text = rows(&map, &catalog, Some("open"), None);
    assert!(open_without_text.is_empty());
    let left = rows(&map, &catalog, None, None);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].first_line, "Typed after open");
}

#[test]
fn b68_a35_key_press_in_open_draft_keeps_rows_unchanged() {
    let mut map = drafts(vec![
        draft("open", ENV, "p1", 20, "Before typing"),
        draft("other", ENV, "p1", 10, "Other"),
    ]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let before = rows(&map, &catalog, Some("open"), Some("Before typing"));
    if let Some(item) = map.get_mut("open") {
        item.text = "After typing".to_string();
    }
    let after = rows(&map, &catalog, Some("open"), Some("Before typing"));
    assert_eq!(before, after);
    assert_eq!(after[0].first_line, "Before typing");
}

#[test]
fn b67_draft_row_debug_shows_no_draft_text() {
    let map = drafts(vec![draft("d1", ENV, "p1", 10, "private draft text")]);
    let catalog = catalog(CatalogPhase::Live, &[("p1", "Work")]);
    let result = rows(&map, &catalog, None, None);
    let debug = format!("{result:?}");
    assert!(!debug.contains("private draft text"));
    assert!(debug.contains("DraftRow"));
}

#[test]
fn b68_open_route_snapshot_changes_only_at_a_route_change() {
    let map = drafts(vec![
        draft("d1", ENV, "p1", 10, "one"),
        draft("d2", ENV, "p1", 20, "two"),
    ]);
    assert_eq!(
        next_open_draft_text(None, Some("d1"), &map, None),
        Some("one".to_string())
    );
    assert_eq!(
        next_open_draft_text(Some("d1"), Some("d1"), &map, Some("snapshot")),
        Some("snapshot".to_string())
    );
    assert_eq!(
        next_open_draft_text(Some("d1"), Some("d2"), &map, Some("snapshot")),
        Some("two".to_string())
    );
    assert_eq!(
        next_open_draft_text(Some("d1"), None, &map, Some("snapshot")),
        None
    );
    assert_eq!(
        next_open_draft_text(None, Some("missing"), &map, None),
        None
    );
}
