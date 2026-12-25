//! Integration tests for spec 14 A12-12 and A12-13 local storage behavior.

mod support;

use std::fs;
use std::time::Duration;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::local_state::{LOCAL_STATE_WRITE_FAILED_NOTICE_ID, LocalState, SidebarState};
use raktar_app::route_view::CatalogData;
use raktar_app::sidebar_frame::SidebarMode;
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{
    DRAFTS_FILE, FileStateStore, LocalStateStore, SIDEBAR_FILE, TEMP_FILE_SUFFIX,
};
use raktar_client::CatalogPhase;
use support::composer::{
    THREAD_ID, connected_snapshot, live_catalog, open_window, settle_poll, wait_for, with_main_view,
};

const CORRUPT_SIDEBAR: &[u8] = b"{corrupt-sidebar";
const CORRUPT_DRAFTS: &[u8] = b"{corrupt-drafts";
const RUNNER_POLL_MS: i64 = 1_000;
const RUNNER_SHUTDOWN_MS: i64 = 2_000;
const OLDER_VISIT_MS: i64 = 100;

fn empty_live_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn connect_with_catalog(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    catalog: CatalogData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    support::draw(visual);
}

fn sidebar_mode(visual: &mut VisualTestContext, window: AnyWindowHandle) -> SidebarMode {
    with_main_view(visual, window, |view, _window, _cx| {
        view.sidebar_frame().view().sidebar
    })
}

#[gpui::test]
fn a12_e11_unreadable_sidebar_and_drafts_start_from_defaults_without_overwrite(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "a12-e11-unreadable", |dir| {
        fs::create_dir(dir.path().join(SIDEBAR_FILE)).expect("create sidebar blocker");
        fs::create_dir(dir.path().join(DRAFTS_FILE)).expect("create drafts blocker");
    });
    connect_with_catalog(&mut visual, window, empty_live_catalog());

    assert_eq!(sidebar_mode(&mut visual, window), SidebarMode::Docked);
    assert_eq!(
        FileStateStore::new(dir.path()).load_state(),
        LocalState::default()
    );

    settle_poll(&mut visual, window);
    support::draw(&mut visual);
    assert!(dir.path().join(SIDEBAR_FILE).is_dir());
    assert!(dir.path().join(DRAFTS_FILE).is_dir());
}

#[gpui::test]
fn a12_e11_corrupt_sidebar_and_drafts_start_from_defaults_without_overwrite(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_window(cx, "a12-e11-corrupt", |dir| {
        fs::write(dir.path().join(SIDEBAR_FILE), CORRUPT_SIDEBAR).expect("write corrupt sidebar");
        fs::write(dir.path().join(DRAFTS_FILE), CORRUPT_DRAFTS).expect("write corrupt drafts");
    });
    connect_with_catalog(&mut visual, window, empty_live_catalog());

    assert_eq!(sidebar_mode(&mut visual, window), SidebarMode::Docked);
    assert_eq!(
        FileStateStore::new(dir.path()).load_state(),
        LocalState::default()
    );

    settle_poll(&mut visual, window);
    support::draw(&mut visual);

    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(store.load_state(), FileStateStore::new(dir.path()));
    runner.poll(RUNNER_POLL_MS);
    runner.shutdown(RUNNER_SHUTDOWN_MS);

    assert_eq!(
        fs::read(dir.path().join(SIDEBAR_FILE)).expect("read sidebar"),
        CORRUPT_SIDEBAR
    );
    assert_eq!(
        fs::read(dir.path().join(DRAFTS_FILE)).expect("read drafts"),
        CORRUPT_DRAFTS
    );
}

#[gpui::test]
fn a12_e12_failed_sidebar_save_keeps_change_in_app_and_older_copy_on_disk(cx: &mut TestAppContext) {
    let older = SidebarState::new()
        .set_sidebar_open(true)
        .record_thread_visit(THREAD_ID, OLDER_VISIT_MS);
    let (dir, window, mut visual) = open_window(cx, "a12-e12-sidebar-fail", |dir| {
        FileStateStore::new(dir.path())
            .save_sidebar(&older)
            .expect("seed older sidebar");
    });
    connect_with_catalog(&mut visual, window, live_catalog(&[THREAD_ID]));
    assert_eq!(sidebar_mode(&mut visual, window), SidebarMode::Docked);

    // A directory at the temp file path makes file creation fail on both platforms.
    let blocker = dir.path().join(format!("{SIDEBAR_FILE}{TEMP_FILE_SUFFIX}"));
    fs::create_dir(&blocker).expect("create temp blocker");

    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    assert_eq!(sidebar_mode(&mut visual, window), SidebarMode::Nothing);

    let notice_shown = wait_for(|| {
        settle_poll(&mut visual, window);
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.notice_ids(cx)
                .iter()
                .any(|id| id == LOCAL_STATE_WRITE_FAILED_NOTICE_ID)
        })
    });
    assert!(notice_shown, "write failure notice must appear");
    assert_eq!(sidebar_mode(&mut visual, window), SidebarMode::Nothing);
    assert_eq!(FileStateStore::new(dir.path()).load_state().sidebar, older);

    fs::remove_dir(&blocker).expect("remove temp blocker");
    let recovered = wait_for(|| {
        settle_poll(&mut visual, window);
        let saved = FileStateStore::new(dir.path()).load_state().sidebar;
        saved.sidebar_open == Some(false)
            && saved.last_visit_times.get(THREAD_ID) == Some(&OLDER_VISIT_MS)
    });
    assert!(recovered, "sidebar change must save after recovery");
}
