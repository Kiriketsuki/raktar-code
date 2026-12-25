//! Window and storage tests for removing cleared empty drafts on save.
//! Spec 14 B29, B30, A14, B167 and 09 B72.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::local_state::{
    Draft, LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT, LocalState, PromotionTarget,
};
use raktar_app::local_time::PresentTime;
use raktar_app::route_view::Route;
use raktar_app::sidebar_discard_host::{SIDEBAR_DISCARD_UNDO_ID, draft_discard_id};
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{DRAFTS_FILE, FileStateStore, LocalStateStore, TEMP_FILE_SUFFIX};
use raktar_app::system_clock::AppClock;
use support::composer::*;

const DRAFT_ID: &str = "draft-clear";
const CHOICE_DRAFT_ID: &str = "draft-choice";
const DISCARD_DRAFT_ID: &str = "draft-discard";
const INITIAL_TEXT: &str = "clear me";
const NEW_TEXT: &str = "saved again";
const DISCARD_TEXT: &str = "keep through undo";
const STORED_PROVIDER: &str = "local";
const STORED_MODEL: &str = "m1";
const STORED_MODE: &str = "ask_first";
const PROMOTED_THREAD_ID: &str = "thread-promoted";
const FIRST_MESSAGE_ID: &str = "message-flight";
const CREATED_AT_MS: i64 = 1;
const START_MS: i64 = 1_000;
const BASE_UNIX_SEC: i64 = 1_798_126_320;
const DRAW_PASSES: usize = 3;

fn bare_draft(id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn select_all_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    }
}

fn try_read_drafts_file(root: &Path) -> Option<BTreeMap<String, Draft>> {
    let raw = fs::read_to_string(root.join(DRAFTS_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn read_drafts_file(root: &Path) -> BTreeMap<String, Draft> {
    let raw = fs::read_to_string(root.join(DRAFTS_FILE)).expect("read drafts file");
    serde_json::from_str(&raw).expect("parse drafts file")
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn open_seeded_draft_window(
    cx: &mut TestAppContext,
    name: &str,
    seeded: Draft,
    open_id: Option<&str>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let draft_id = seeded.draft_id.clone();
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        let map = BTreeMap::from([(draft_id, seeded)]);
        FileStateStore::new(dir.path())
            .save_drafts(&map)
            .expect("save draft");
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
    });
    draw_settled(&mut visual);
    if let Some(open_id) = open_id {
        with_main_view(&mut visual, window, |view, window, cx| {
            view.open_route(
                Route::Draft {
                    draft_id: open_id.to_string(),
                },
                window,
                cx,
            );
        });
        support::activate(&mut visual);
        draw_settled(&mut visual);
    }
    (dir, window, visual)
}

fn clear_composer(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    assert!(composer_focused(visual, window), "composer holds focus");
    support::press(visual, select_all_shortcut());
    support::press(visual, "backspace");
    support::draw(visual);
    assert_eq!(composer_text(visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn a14_b29_b30_clearing_saved_draft_removes_it_from_drafts_file(cx: &mut TestAppContext) {
    let seeded = bare_draft(DRAFT_ID, INITIAL_TEXT);
    let (dir, window, mut visual) =
        open_seeded_draft_window(cx, "a14-clear-draft", seeded, Some(DRAFT_ID));
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(INITIAL_TEXT)
    );

    clear_composer(&mut visual, window);

    let cleared = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path()).is_some_and(|drafts| !drafts.contains_key(DRAFT_ID))
    });
    assert!(cleared, "drafts.json drops the cleared draft on save");

    let on_disk = read_drafts_file(dir.path());
    assert!(!on_disk.contains_key(DRAFT_ID));
    assert!(
        !FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .contains_key(DRAFT_ID)
    );
}

#[test]
fn b30_b167_draft_with_choice_promotion_target_or_first_message_stays_on_save() {
    let dir = TempDir::new("b30-b167-save-keep");
    let store = FileStateStore::new(dir.path());

    let mut provider = bare_draft("draft-provider", "");
    provider.configured_provider = Some(STORED_PROVIDER.to_string());
    let mut model = bare_draft("draft-model", "");
    model.model = Some(STORED_MODEL.to_string());
    let mut mode = bare_draft("draft-mode", "");
    mode.permission_mode = Some(STORED_MODE.to_string());
    let mut promoting = bare_draft("draft-promoting", "");
    promoting.promotion_target = Some(PromotionTarget {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: PROMOTED_THREAD_ID.to_string(),
    });
    let mut first_message = bare_draft("draft-first-msg", "");
    first_message.first_message_id = Some(FIRST_MESSAGE_ID.to_string());
    let empty = bare_draft("draft-empty", "");

    let map = BTreeMap::from([
        (provider.draft_id.clone(), provider),
        (model.draft_id.clone(), model),
        (mode.draft_id.clone(), mode),
        (promoting.draft_id.clone(), promoting),
        (first_message.draft_id.clone(), first_message),
        (empty.draft_id.clone(), empty),
    ]);
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    runner.set_drafts(map, START_MS);
    runner.flush_now(START_MS + 1);
    runner.shutdown(START_MS + 2);

    let on_disk = read_drafts_file(dir.path());
    let keys: Vec<&str> = on_disk.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "draft-first-msg",
            "draft-mode",
            "draft-model",
            "draft-promoting",
            "draft-provider",
        ]
    );
}

#[gpui::test]
fn b30_clearing_draft_with_stored_choice_keeps_it_in_drafts_file(cx: &mut TestAppContext) {
    let mut seeded = bare_draft(CHOICE_DRAFT_ID, INITIAL_TEXT);
    seeded.permission_mode = Some(STORED_MODE.to_string());
    let (dir, window, mut visual) =
        open_seeded_draft_window(cx, "b30-clear-choice", seeded, Some(CHOICE_DRAFT_ID));
    clear_composer(&mut visual, window);

    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path()).is_some_and(|drafts| {
            drafts.get(CHOICE_DRAFT_ID).is_some_and(|draft| {
                draft.text.is_empty() && draft.permission_mode.as_deref() == Some(STORED_MODE)
            })
        })
    });
    assert!(saved, "draft with stored choice stays in drafts.json");
    let on_disk = read_drafts_file(dir.path());
    assert!(on_disk.get(CHOICE_DRAFT_ID).is_some_and(|draft| {
        draft.text.is_empty() && draft.permission_mode.as_deref() == Some(STORED_MODE)
    }));
}

#[gpui::test]
fn b29_b30_open_cleared_draft_keeps_working_and_new_text_saves_it_again(cx: &mut TestAppContext) {
    let seeded = bare_draft(DRAFT_ID, INITIAL_TEXT);
    let (dir, window, mut visual) =
        open_seeded_draft_window(cx, "b29-retype-cleared", seeded, Some(DRAFT_ID));
    clear_composer(&mut visual, window);

    let cleared = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path()).is_some_and(|drafts| !drafts.contains_key(DRAFT_ID))
    });
    assert!(cleared, "cleared open draft leaves drafts.json");

    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| view
            .route()
            .clone()),
        Route::Draft {
            draft_id: DRAFT_ID.to_string()
        }
    );
    assert!(composer_focused(&mut visual, window));
    visual.simulate_input(NEW_TEXT);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(NEW_TEXT)
    );

    let resaved = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path())
            .is_some_and(|drafts| drafts.get(DRAFT_ID).is_some_and(|d| d.text == NEW_TEXT))
    });
    assert!(resaved, "new text in the open draft saves it again");
    assert_eq!(
        read_drafts_file(dir.path())
            .get(DRAFT_ID)
            .map(|draft| draft.text.as_str()),
        Some(NEW_TEXT)
    );
}

#[gpui::test]
fn b29_b72_discard_and_undo_removes_then_restores_draft_in_file(cx: &mut TestAppContext) {
    let seeded = bare_draft(DISCARD_DRAFT_ID, DISCARD_TEXT);
    let (dir, window, mut visual) = open_seeded_draft_window(cx, "b29-discard-undo", seeded, None);
    visual.update(|_, cx| cx.set_global(AppClock(PresentTime::from_unix_seconds(BASE_UNIX_SEC))));
    draw_settled(&mut visual);

    let row_bounds =
        support::bounds_of(&mut visual, &draft_row_id(DISCARD_DRAFT_ID)).expect("draft row bounds");
    visual.simulate_mouse_move(row_bounds.center(), None, Modifiers::none());
    draw_settled(&mut visual);
    let discard_bounds = support::bounds_of(&mut visual, &draft_discard_id(DISCARD_DRAFT_ID))
        .expect("draft discard control");
    visual.simulate_click(discard_bounds.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(&mut visual);

    let removed = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path())
            .is_some_and(|drafts| !drafts.contains_key(DISCARD_DRAFT_ID))
    });
    assert!(removed, "discarded draft leaves drafts.json");

    let undo_bounds =
        support::bounds_of(&mut visual, SIDEBAR_DISCARD_UNDO_ID).expect("discard undo control");
    visual.simulate_click(undo_bounds.center(), Modifiers::none());
    visual.run_until_parked();
    draw_settled(&mut visual);

    let restored = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path()).is_some_and(|drafts| {
            drafts
                .get(DISCARD_DRAFT_ID)
                .is_some_and(|draft| draft.text == DISCARD_TEXT)
        })
    });
    assert!(restored, "undo restores the discarded draft to drafts.json");
    assert_eq!(
        read_drafts_file(dir.path())
            .get(DISCARD_DRAFT_ID)
            .map(|draft| draft.text.as_str()),
        Some(DISCARD_TEXT)
    );
}

#[gpui::test]
fn e12_failed_clear_save_keeps_previous_file_and_clears_after_retry(cx: &mut TestAppContext) {
    let seeded = bare_draft(DRAFT_ID, INITIAL_TEXT);
    let (dir, window, mut visual) =
        open_seeded_draft_window(cx, "e12-clear-fail", seeded, Some(DRAFT_ID));
    let blocker = dir.path().join(format!("{DRAFTS_FILE}{TEMP_FILE_SUFFIX}"));
    fs::create_dir_all(&blocker).expect("block draft temp");

    clear_composer(&mut visual, window);

    let noticed = wait_for(|| {
        settle_poll(&mut visual, window);
        support::a11y_tree(&mut visual).contains(LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT)
    });
    assert!(noticed, "save failure notice appears");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    assert_eq!(
        read_drafts_file(dir.path())
            .get(DRAFT_ID)
            .map(|draft| draft.text.as_str()),
        Some(INITIAL_TEXT)
    );

    fs::remove_dir(&blocker).expect("free draft temp");
    let cleared = wait_for(|| {
        settle_poll(&mut visual, window);
        try_read_drafts_file(dir.path()).is_some_and(|drafts| !drafts.contains_key(DRAFT_ID))
    });
    assert!(cleared, "retry removes the cleared draft after disk frees");
}
