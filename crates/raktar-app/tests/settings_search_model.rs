//! Pure unit tests for settings search matching and row scroll rules.

use std::collections::HashSet;

use raktar_app::keyboard_bindings_texts;
use raktar_app::open_parts::{EscapeOutcome, OpenParts};
use raktar_app::settings_model::{SettingsPageId, available_pages};
use raktar_app::settings_search_model::{
    PageSearchEntries, ROW_SCROLL_EPSILON, SearchOutcome, SearchPartsInput, SearchPartsPlan,
    SearchResult, SettingEntry, has_search_text, page_entries, resolve_search_parts,
    scroll_offset_for_row, search_available_settings, search_settings, searchable_pages,
};
use raktar_app::settings_search_texts::{result_aria_label, result_element_id, search_status_text};
use raktar_app::settings_texts;

const SAMPLE_PAGES: [PageSearchEntries; 2] = [
    PageSearchEntries {
        page: SettingsPageId::BasicPreferences,
        page_title: "Basic preferences",
        settings: &[
            SettingEntry {
                row_id: "language",
                name: "Interface language",
                description: "Choose the language of the app.",
            },
            SettingEntry {
                row_id: "clock",
                name: "Clock format",
                description: "Choose how times of day show in the timeline.",
            },
        ],
    },
    PageSearchEntries {
        page: SettingsPageId::LookSettings,
        page_title: "Look settings",
        settings: &[SettingEntry {
            row_id: "appearance",
            name: "Appearance mode",
            description: "Choose the light, dark, or system palette.",
        }],
    },
];

fn row_ids(outcome: SearchOutcome) -> Vec<&'static str> {
    match outcome {
        SearchOutcome::Matches(results) => results.into_iter().map(|item| item.row_id).collect(),
        other => panic!("expected matches, got {other:?}"),
    }
}

#[test]
fn b5_every_available_page_has_valid_unique_search_entries() {
    let available = available_pages();
    assert_eq!(available.len(), 5);
    let searchable = searchable_pages();
    let available_ids: Vec<SettingsPageId> = available.iter().map(|def| def.id).collect();
    let searchable_ids: Vec<SettingsPageId> = searchable.iter().map(|page| page.page).collect();
    assert_eq!(searchable_ids, available_ids);

    let mut seen_ids = HashSet::new();
    for (def, page) in available.iter().zip(searchable.iter()) {
        assert_eq!(page.page_title, def.title);
        assert_eq!(page.settings, page_entries(def.id));
        assert!(
            !page.settings.is_empty(),
            "page {:?} must have search entries",
            def.id
        );
        for entry in page.settings {
            assert!(!entry.row_id.is_empty());
            assert!(!entry.name.is_empty());
            assert!(!entry.description.is_empty());
            assert!(
                seen_ids.insert(entry.row_id),
                "duplicate row id: {}",
                entry.row_id
            );
        }
    }
}

#[test]
fn b5_keyboard_bindings_page_matches_page_name_action_and_description() {
    let want = vec![SearchResult {
        page: SettingsPageId::KeyboardBindings,
        page_title: settings_texts::PAGE_KEYBOARD_TITLE,
        row_id: keyboard_bindings_texts::ROW_NEW_THREAD_ID,
        name: keyboard_bindings_texts::SECTION_NEW_THREAD,
        description: keyboard_bindings_texts::PAGE_DESCRIPTION,
    }];
    assert_eq!(
        search_available_settings(settings_texts::PAGE_KEYBOARD_TITLE),
        SearchOutcome::Matches(want.clone())
    );
    assert_eq!(
        search_available_settings(keyboard_bindings_texts::SECTION_NEW_THREAD),
        SearchOutcome::Matches(want.clone())
    );
    assert_eq!(
        search_available_settings("creating a new thread"),
        SearchOutcome::Matches(want)
    );
}

#[test]
fn b5_empty_and_whitespace_queries_are_inactive() {
    assert!(!has_search_text(""));
    assert!(has_search_text(" "));
    assert!(has_search_text("clock"));
    assert_eq!(search_settings(&SAMPLE_PAGES, ""), SearchOutcome::Inactive);
    assert_eq!(
        search_settings(&SAMPLE_PAGES, "   \t\n "),
        SearchOutcome::Inactive
    );
    assert_eq!(search_available_settings(""), SearchOutcome::Inactive);
    assert_eq!(search_available_settings("  \t "), SearchOutcome::Inactive);
}

#[test]
fn b5_page_title_match_returns_all_rows_in_order_without_duplicates() {
    let outcome = search_settings(&SAMPLE_PAGES, "  BASIC PREFERENCES  ");
    assert_eq!(row_ids(outcome), vec!["language", "clock"]);

    let overlap = search_settings(&SAMPLE_PAGES, "  SETTINGS ");
    assert_eq!(row_ids(overlap), vec!["appearance"]);
}

#[test]
fn b5_setting_name_and_description_match_trimmed_case_insensitively() {
    let by_name = search_settings(&SAMPLE_PAGES, "  cLoCk FoRmAt ");
    assert_eq!(
        by_name,
        SearchOutcome::Matches(vec![SearchResult {
            page: SettingsPageId::BasicPreferences,
            page_title: "Basic preferences",
            row_id: "clock",
            name: "Clock format",
            description: "Choose how times of day show in the timeline.",
        }])
    );

    let by_description = search_settings(&SAMPLE_PAGES, "  DARK, OR SYSTEM ");
    assert_eq!(row_ids(by_description), vec!["appearance"]);
}

#[test]
fn b5_results_follow_page_and_row_order_without_duplicates() {
    let sample_order = search_settings(&SAMPLE_PAGES, "the");
    assert_eq!(
        row_ids(sample_order),
        vec!["language", "clock", "appearance"]
    );

    let available = searchable_pages();
    let expected: Vec<&'static str> = available
        .iter()
        .flat_map(|page| page.settings.iter().map(|entry| entry.row_id))
        .collect();
    let available_match = search_available_settings("the");
    assert_eq!(row_ids(available_match), expected);

    let multi_field = [PageSearchEntries {
        page: SettingsPageId::BasicPreferences,
        page_title: "Clock page",
        settings: &[SettingEntry {
            row_id: "clock",
            name: "Clock format",
            description: "Choose the clock format.",
        }],
    }];
    assert_eq!(
        row_ids(search_settings(&multi_field, "clock")),
        vec!["clock"]
    );
}

#[test]
fn e7_non_matching_query_returns_no_match() {
    assert_eq!(
        search_settings(&SAMPLE_PAGES, "zzzz-no-setting-here"),
        SearchOutcome::NoMatch
    );
    assert_eq!(
        search_available_settings("zzzz-no-setting-here"),
        SearchOutcome::NoMatch
    );
}

#[test]
fn a2_result_helpers_format_ids_and_labels() {
    assert_eq!(result_element_id("clock"), "settings-search-result-clock");
    assert_eq!(
        result_aria_label(
            "Clock format",
            "Basic preferences",
            "Choose how times of day show in the timeline."
        ),
        "Clock format, Basic preferences. Choose how times of day show in the timeline."
    );
    assert_eq!(search_status_text(None), "");
    assert_eq!(search_status_text(Some(0)), "No settings match");
    assert_eq!(search_status_text(Some(1)), "1 matching setting");
    assert_eq!(search_status_text(Some(3)), "3 matching settings");
}

#[test]
fn b6_scroll_offset_for_visible_and_non_scrollable_rows_is_none() {
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 200.0, 600.0, 150.0, 80.0, 16.0),
        None
    );
    assert_eq!(
        scroll_offset_for_row(
            100.0,
            400.0,
            200.0,
            600.0,
            100.0 - ROW_SCROLL_EPSILON,
            400.0 + 2.0 * ROW_SCROLL_EPSILON,
            16.0
        ),
        None
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 0.0, 0.0, 600.0, 80.0, 16.0),
        None
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 0.0, 0.0, 600.0, 200.0, 80.0, 16.0),
        None
    );
}

#[test]
fn b6_scroll_offset_moves_offscreen_rows_and_clamps_to_bounds() {
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 200.0, 600.0, 460.0, 80.0, 16.0),
        Some(544.0)
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 200.0, 600.0, 520.0, 80.0, 16.0),
        Some(600.0)
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 500.0, 600.0, 20.0, 80.0, 16.0),
        Some(404.0)
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 200.0, 600.0, 50.0, 80.0, 16.0),
        Some(0.0)
    );
    assert_eq!(
        scroll_offset_for_row(100.0, 400.0, 0.0, 600.0, 50.0, 80.0, 16.0),
        None
    );
}

#[test]
fn b6_scroll_offset_rejects_non_finite_inputs() {
    let bad_values = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for bad in bad_values {
        assert_eq!(
            scroll_offset_for_row(bad, 400.0, 0.0, 600.0, 500.0, 80.0, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, bad, 0.0, 600.0, 500.0, 80.0, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, 400.0, bad, 600.0, 500.0, 80.0, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, 400.0, 0.0, bad, 500.0, 80.0, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, 400.0, 0.0, 600.0, bad, 80.0, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, 400.0, 0.0, 600.0, 500.0, bad, 16.0),
            None
        );
        assert_eq!(
            scroll_offset_for_row(100.0, 400.0, 0.0, 600.0, 500.0, 80.0, bad),
            None
        );
    }
}

const fn parts_case(
    previous_narrow: Option<bool>,
    narrow: bool,
    has_text: bool,
    overlay_open: bool,
    part_above_settings: bool,
    want: (bool, bool, bool),
) -> (SearchPartsInput, SearchPartsPlan) {
    (
        SearchPartsInput {
            previous_narrow,
            narrow,
            has_text,
            overlay_open,
            part_above_settings,
        },
        SearchPartsPlan {
            overlay_open: want.0,
            panel_part: want.1,
            query_part: want.2,
        },
    )
}

const SEARCH_PARTS_TABLE: [(SearchPartsInput, SearchPartsPlan); 13] = [
    parts_case(
        Some(false),
        false,
        false,
        false,
        false,
        (false, false, false),
    ),
    parts_case(Some(false), false, true, false, false, (false, false, true)),
    parts_case(Some(false), false, true, false, true, (false, false, true)),
    parts_case(Some(true), false, true, true, true, (false, false, true)),
    parts_case(
        Some(false),
        true,
        false,
        false,
        false,
        (false, false, false),
    ),
    parts_case(Some(false), true, true, false, false, (true, true, true)),
    parts_case(Some(false), true, true, false, true, (false, false, false)),
    parts_case(Some(true), true, false, false, false, (false, false, false)),
    parts_case(Some(true), true, true, false, false, (false, false, false)),
    parts_case(Some(true), true, true, false, true, (false, false, false)),
    parts_case(Some(true), true, false, true, false, (true, true, false)),
    parts_case(Some(true), true, true, true, false, (true, true, true)),
    parts_case(None, true, true, true, true, (true, true, true)),
];

#[test]
fn m5_search_parts_rule_table_covers_width_text_overlay_and_part_above() {
    for (input, want) in SEARCH_PARTS_TABLE {
        assert_eq!(resolve_search_parts(input), want, "input={input:?}");
    }
}

#[test]
fn m5_open_above_keeps_dialog_on_top_and_preserves_escape_order() {
    let parts = OpenParts::new()
        .open("settings-screen")
        .open("reset-dialog")
        .open_above("settings-search-panel", "settings-screen")
        .open_above("settings-search-query", "settings-search-panel");
    assert!(parts.has_part_above(
        "settings-screen",
        &["settings-search-panel", "settings-search-query"],
        "-overlay",
    ));
    let ids: Vec<&str> = parts.part_ids().collect();
    assert_eq!(
        ids,
        vec![
            "settings-screen",
            "settings-search-panel",
            "settings-search-query",
            "reset-dialog",
        ]
    );
    let (parts, first) = parts.escape(false);
    assert_eq!(first, EscapeOutcome::ClosedTop("reset-dialog".to_string()));
    assert!(!parts.has_part_above(
        "settings-screen",
        &["settings-search-panel", "settings-search-query"],
        "-overlay",
    ));
    let (parts, second) = parts.escape(false);
    assert_eq!(
        second,
        EscapeOutcome::ClosedTop("settings-search-query".to_string())
    );
    let (parts, third) = parts.escape(false);
    assert_eq!(
        third,
        EscapeOutcome::ClosedTop("settings-search-panel".to_string())
    );
    let (parts, fourth) = parts.escape(false);
    assert_eq!(
        fourth,
        EscapeOutcome::ClosedTop("settings-screen".to_string())
    );
    assert!(parts.is_empty());
}
