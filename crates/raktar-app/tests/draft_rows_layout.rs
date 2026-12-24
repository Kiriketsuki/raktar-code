mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::{TestAppContext, px};
use raktar_app::catalog_data::{CatalogData, ProjectRow};
use raktar_app::draft_rows_view::DRAFT_ROW_FIRST_LINE_ID;
use raktar_app::local_state::Draft;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::CatalogPhase;
use support::composer::{connected_snapshot, open_window, with_main_view};

fn long_name_draft() -> Draft {
    Draft {
        draft_id: "draft-a".to_string(),
        environment_id: "env-1".to_string(),
        project_id: "p1".to_string(),
        created_at_ms: 1_000,
        text: "Draft body".to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

#[gpui::test]
fn b67_a35_long_project_name_keeps_first_line_width(cx: &mut TestAppContext) {
    let long_name = "p".repeat(80);
    let (_dir, window, mut visual) = open_window(cx, "draft-long-project", |dir| {
        let mut drafts = BTreeMap::new();
        drafts.insert("draft-a".to_string(), long_name_draft());
        FileStateStore::new(dir.path())
            .save_drafts(&drafts)
            .expect("save drafts");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    let data = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: long_name,
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: Vec::new().into(),
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    support::draw(&mut visual);
    let bounds = visual
        .debug_bounds(DRAFT_ROW_FIRST_LINE_ID)
        .expect("first line bounds");
    assert!(bounds.size.width > px(0.0));
}
