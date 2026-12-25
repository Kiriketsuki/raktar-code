use std::sync::Arc;

use raktar_client::CatalogPhase;

use super::{
    MenuRect, ROW_MENU_DELETE_INDEX, ROW_MENU_EDGE_MARGIN, ROW_MENU_RENAME_INDEX, RowMenuAction,
    RowMenuState, clamp_menu_position, estimated_menu_height, is_row_menu_key, is_row_rename_key,
    row_menu_entries,
};
use crate::catalog_data::{CatalogData, ThreadRow};
use crate::shortcuts::Platform;
use crate::thread_actions_texts::{MENU_DELETE_LABEL, MENU_RENAME_LABEL, NO_OPERATE_SCOPE_REASON};

fn live_catalog(ids: &[&str]) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(
            ids.iter()
                .map(|id| ThreadRow::plain(*id, "p1", format!("Title {id}")))
                .collect(),
        ),
    }
}

#[test]
fn b74_b24_b48_a13_a17_entries_hold_only_rename_and_delete_with_scope_rule() {
    let enabled = row_menu_entries(true);
    assert_eq!(enabled.len(), 2);
    assert_eq!(enabled[ROW_MENU_RENAME_INDEX].label, MENU_RENAME_LABEL);
    assert!(enabled[ROW_MENU_RENAME_INDEX].enabled);
    assert!(!enabled[ROW_MENU_RENAME_INDEX].destructive);
    assert_eq!(enabled[ROW_MENU_RENAME_INDEX].disabled_reason, None);
    assert_eq!(enabled[ROW_MENU_DELETE_INDEX].label, MENU_DELETE_LABEL);
    assert!(enabled[ROW_MENU_DELETE_INDEX].enabled);
    assert!(enabled[ROW_MENU_DELETE_INDEX].destructive);

    let disabled = row_menu_entries(false);
    assert_eq!(disabled.len(), 2);
    for entry in disabled {
        assert!(!entry.enabled);
        assert_eq!(entry.disabled_reason, Some(NO_OPERATE_SCOPE_REASON));
    }
}

fn menu_key(key: &str, shift: bool, platform: Platform) -> bool {
    is_row_menu_key(key, shift, false, false, false, false, platform)
}

#[test]
fn b73_a37_keyboard_triggers_work_on_windows_and_linux_not_macos() {
    assert!(menu_key("contextmenu", false, Platform::Other));
    assert!(menu_key("menu", false, Platform::Other));
    assert!(menu_key("f10", true, Platform::Other));
    assert!(!menu_key("f10", false, Platform::Other));
    assert!(!menu_key("contextmenu", false, Platform::MacOs));
    assert!(!menu_key("f10", true, Platform::MacOs));
    assert!(is_row_rename_key("f2", false, false, false, false, false));
    assert!(!is_row_rename_key("f2", true, false, false, false, false));
}

#[test]
fn clamp_menu_position_keeps_menu_inside_window() {
    let clamped = clamp_menu_position(
        980.0,
        740.0,
        240.0,
        80.0,
        1000.0,
        760.0,
        ROW_MENU_EDGE_MARGIN,
    );
    assert_eq!(
        clamped,
        MenuRect {
            left: 752.0,
            top: 672.0
        }
    );

    let top_left =
        clamp_menu_position(-20.0, 0.0, 240.0, 80.0, 1000.0, 760.0, ROW_MENU_EDGE_MARGIN);
    assert_eq!(
        top_left,
        MenuRect {
            left: 8.0,
            top: 8.0
        }
    );
}

#[test]
fn row_menu_closes_when_its_row_leaves_live_catalog() {
    let state = RowMenuState::new().open(
        "t1",
        MenuRect {
            left: 20.0,
            top: 40.0,
        },
        false,
    );
    let (state, closed) = state.on_catalog_changed(&live_catalog(&["t1", "t2"]));
    assert!(!closed);
    assert!(state.is_open());

    let (state, closed) = state.on_catalog_changed(&live_catalog(&["t2"]));
    assert!(closed);
    assert!(!state.is_open());
}

#[test]
fn row_menu_select_respects_scope_and_returns_thread_action() {
    let state = RowMenuState::new().open(
        "t1",
        MenuRect {
            left: 20.0,
            top: 40.0,
        },
        true,
    );
    let (state, none) = state.take_selection(ROW_MENU_RENAME_INDEX, false);
    assert_eq!(none, None);
    assert!(state.is_open());

    let (state, selected) = state.take_selection(ROW_MENU_DELETE_INDEX, true);
    assert_eq!(selected, Some(("t1".to_string(), RowMenuAction::Delete)));
    assert!(!state.is_open());
}

#[test]
fn d1_d7_d18_menu_closes_on_retired_row_and_environment_change_and_sizes_two_line_reason() {
    let state = RowMenuState::new().open(
        "t1",
        MenuRect {
            left: 20.0,
            top: 40.0,
        },
        false,
    );
    let mut retired_row = ThreadRow::plain("t1", "p1", "Title t1");
    retired_row.retired = true;
    let retired_catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(vec![retired_row]),
    };
    let (state, closed) = state.on_catalog_changed(&retired_catalog);
    assert!(closed);
    assert!(!state.is_open());

    let state = RowMenuState::new().open(
        "t1",
        MenuRect {
            left: 20.0,
            top: 40.0,
        },
        true,
    );
    let (state, closed) = state.on_environment_changed();
    assert!(closed);
    assert!(!state.is_open());

    assert!(estimated_menu_height(false) >= estimated_menu_height(true) + 60.0);
}
