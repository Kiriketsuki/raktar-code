use std::sync::Arc;

use raktar_client::CatalogPhase;

use super::{RenameBlurCause, RenameEffect, RenameKey, RenameTarget, ThreadRenameModel};
use crate::catalog_data::{CatalogData, ThreadRow};
use crate::thread_actions_texts::{
    RENAME_BLANK_NOTICE_ID, RENAME_DISCONNECTED_NOTICE_ID, RENAME_IN_FLIGHT_NOTICE_ID,
};

fn catalog(phase: CatalogPhase, rows: &[(&str, &str)]) -> CatalogData {
    CatalogData {
        phase,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(
            rows.iter()
                .map(|(id, title)| ThreadRow::plain(*id, "p1", *title))
                .collect(),
        ),
    }
}

fn id_ok(value: &str) -> impl FnOnce() -> Result<String, String> + '_ {
    move || Ok(value.to_string())
}

fn start_open(
    model: ThreadRenameModel,
    thread_id: &str,
    target: RenameTarget,
    title: &str,
) -> (ThreadRenameModel, Vec<RenameEffect>) {
    model.start(thread_id, target, title, true, true, id_ok("cmd-prev"))
}

#[test]
fn b19_b5_start_blocked_without_operate_scope() {
    let (model, effects) = ThreadRenameModel::new().start(
        "t1",
        RenameTarget::SidebarRow,
        "Old",
        false,
        true,
        id_ok("cmd-no"),
    );
    assert!(!model.is_open());
    assert!(effects.is_empty());

    let (model, effects) = ThreadRenameModel::new().start(
        "t1",
        RenameTarget::TopBar,
        "Old",
        false,
        true,
        id_ok("cmd-no"),
    );
    assert!(!model.is_open());
    assert!(effects.is_empty());
}

#[test]
fn b20_b21_e1_e2_enter_commits_once_and_trailing_blur_sends_nothing() {
    let (model, effects) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    assert!(matches!(
        effects.as_slice(),
        [RenameEffect::OpenField {
            thread_id,
            target: RenameTarget::SidebarRow,
            initial_title
        }] if thread_id == "t1" && initial_title == "Old"
    ));

    let model = model.set_draft("  New Title \t ");
    let (model, effects) = model.on_key(RenameKey::Enter, false, false, true, true, id_ok("cmd-1"));
    assert!(!model.is_open());
    assert!(model.is_in_flight("t1"));
    assert_eq!(
        effects,
        vec![
            RenameEffect::CloseField {
                restore_row_focus: true
            },
            RenameEffect::SendRename {
                command_id: "cmd-1".to_string(),
                thread_id: "t1".to_string(),
                title: "New Title".to_string(),
            },
        ]
    );

    let (model, blur_effects) =
        model.on_blur(RenameBlurCause::Other, true, true, id_ok("cmd-never"));
    assert!(blur_effects.is_empty());
    assert!(model.is_in_flight("t1"));
}

#[test]
fn b20_escape_never_commits_and_trailing_blur_sends_nothing() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("Edited");
    let (model, effects) =
        model.on_key(RenameKey::Escape, false, false, true, true, id_ok("cmd-1"));
    assert!(!model.is_open());
    assert_eq!(
        effects,
        vec![RenameEffect::CloseField {
            restore_row_focus: true
        }]
    );
    let (_model, blur_effects) = model.on_blur(RenameBlurCause::Other, true, true, id_ok("cmd-2"));
    assert!(blur_effects.is_empty());
}

#[test]
fn b20_enter_during_ime_composition_or_repeat_does_not_commit() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("Composed");
    let (model, ime_effects) =
        model.on_key(RenameKey::Enter, false, true, true, true, id_ok("cmd-ime"));
    assert!(model.is_open());
    assert!(ime_effects.is_empty());

    let (model, repeat_effects) =
        model.on_key(RenameKey::Enter, true, false, true, true, id_ok("cmd-rep"));
    assert!(model.is_open());
    assert!(repeat_effects.is_empty());
}

fn open_with_draft(target: RenameTarget, draft: &str) -> ThreadRenameModel {
    let (model, _) = start_open(ThreadRenameModel::new(), "t1", target, "Old");
    model.set_draft(draft)
}

fn close_effect(restore_row_focus: bool) -> RenameEffect {
    RenameEffect::CloseField { restore_row_focus }
}

#[test]
fn b20_11_b3_blur_rules_for_sidebar_top_bar_button_and_window_deactivation() {
    let model = open_with_draft(RenameTarget::TopBar, "Draft");
    let (model, deactivated) = model.on_blur(
        RenameBlurCause::WindowDeactivated,
        true,
        true,
        id_ok("cmd-1"),
    );
    assert!(model.is_open());
    assert!(deactivated.is_empty());

    let (model, to_button) =
        model.on_blur(RenameBlurCause::MovedToButton, true, true, id_ok("cmd-2"));
    assert!(!model.is_open());
    assert_eq!(to_button, vec![close_effect(false)]);

    let model = open_with_draft(RenameTarget::TopBar, "Saved via blur");
    let (_model, other_blur) = model.on_blur(RenameBlurCause::Other, true, true, id_ok("cmd-3"));
    assert_eq!(
        other_blur,
        vec![
            close_effect(false),
            RenameEffect::SendRename {
                command_id: "cmd-3".to_string(),
                thread_id: "t1".to_string(),
                title: "Saved via blur".to_string(),
            },
        ]
    );

    let model = open_with_draft(RenameTarget::SidebarRow, "Sidebar button blur");
    let (_model, sidebar_button_blur) =
        model.on_blur(RenameBlurCause::MovedToButton, true, true, id_ok("cmd-4"));
    assert!(matches!(
        sidebar_button_blur.as_slice(),
        [RenameEffect::CloseField { restore_row_focus: false }, RenameEffect::SendRename { title, .. }]
            if title == "Sidebar button blur"
    ));
}

#[test]
fn b21_e1_e2_e14_blank_unchanged_and_disconnected_commits() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("   \t  ");
    let (_model, blank) = model.on_key(RenameKey::Enter, false, false, true, true, id_ok("cmd-1"));
    assert!(matches!(
        blank.as_slice(),
        [
            RenameEffect::CloseField { .. },
            RenameEffect::ShowWarning { id, .. }
        ] if id == RENAME_BLANK_NOTICE_ID
    ));

    let (model, _) = start_open(ThreadRenameModel::new(), "t1", RenameTarget::TopBar, "Old");
    let model = model.set_draft("  Old  ");
    let (_model, unchanged) =
        model.on_key(RenameKey::Enter, false, false, true, true, id_ok("cmd-2"));
    assert_eq!(
        unchanged,
        vec![RenameEffect::CloseField {
            restore_row_focus: false
        }]
    );

    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("Offline");
    let (_model, offline) =
        model.on_key(RenameKey::Enter, false, false, false, true, id_ok("cmd-3"));
    assert!(matches!(
        offline.as_slice(),
        [
            RenameEffect::CloseField { .. },
            RenameEffect::ShowError { id, .. }
        ] if id == RENAME_DISCONNECTED_NOTICE_ID
    ));
}

#[test]
fn external_title_update_keeps_typed_draft_and_scroll_out_keeps_field_open() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("Typing");
    let (model, effects) = model.on_catalog_changed(&catalog(
        CatalogPhase::Live,
        &[("t2", "Newer"), ("t1", "Remote Title")],
    ));
    assert!(effects.is_empty());
    assert!(model.is_open());
    assert_eq!(
        model.active().map(|session| session.draft_text()),
        Some("Typing")
    );
    assert_eq!(
        model.active().map(|session| session.server_title()),
        Some("Remote Title")
    );

    let (model, scrolled) =
        model.on_blur(RenameBlurCause::RowScrolledOut, true, true, id_ok("cmd-1"));
    assert!(scrolled.is_empty());
    assert!(model.is_open());
    assert_eq!(
        model.active().map(|session| session.draft_text()),
        Some("Typing")
    );

    let (model, removed) =
        model.on_catalog_changed(&catalog(CatalogPhase::Live, &[("t2", "Newer")]));
    assert!(!model.is_open());
    assert_eq!(
        removed,
        vec![RenameEffect::CloseField {
            restore_row_focus: false
        }]
    );
}

#[test]
fn second_rename_while_in_flight_warns_and_failure_notifies_and_unlocks() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("First");
    let (model, _) = model.on_key(RenameKey::Enter, false, false, true, true, id_ok("cmd-1"));
    assert!(model.is_in_flight("t1"));

    let (model, second) = start_open(model, "t1", RenameTarget::TopBar, "Old");
    assert!(!model.is_open());
    assert!(matches!(
        second.as_slice(),
        [RenameEffect::ShowWarning { id, .. }] if id == RENAME_IN_FLIGHT_NOTICE_ID
    ));

    let (model, other_thread) = start_open(model, "t2", RenameTarget::SidebarRow, "Two");
    assert!(model.is_editing("t2", RenameTarget::SidebarRow));
    assert_eq!(other_thread.len(), 1);

    let (model, failed) = model.on_command_finished("cmd-1", Err("server error".to_string()));
    assert!(!model.is_in_flight("t1"));
    assert!(matches!(
        failed.as_slice(),
        [RenameEffect::ShowError { text, reason, .. }]
            if text.contains("server error") && reason == "server error"
    ));

    let (model, reopened) = start_open(model, "t1", RenameTarget::SidebarRow, "Old");
    assert!(model.is_editing("t1", RenameTarget::SidebarRow));
    assert_eq!(reopened.len(), 2);
}

fn assert_second_rename_commits_first() -> ThreadRenameModel {
    let model = open_with_draft(RenameTarget::SidebarRow, "Edited One");
    let (model, effects) = model.start(
        "t2",
        RenameTarget::TopBar,
        "Two",
        true,
        true,
        id_ok("cmd-first"),
    );
    assert!(model.is_editing("t2", RenameTarget::TopBar));
    assert!(model.is_in_flight("t1"));
    assert_eq!(
        effects,
        vec![
            close_effect(false),
            RenameEffect::SendRename {
                command_id: "cmd-first".to_string(),
                thread_id: "t1".to_string(),
                title: "Edited One".to_string(),
            },
            RenameEffect::OpenField {
                thread_id: "t2".to_string(),
                target: RenameTarget::TopBar,
                initial_title: "Two".to_string(),
            },
        ]
    );
    model
}

fn retired_catalog(id: &str, title: &str) -> CatalogData {
    let mut retired = ThreadRow::plain(id, "p1", title);
    retired.retired = true;
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(vec![retired]),
    }
}

#[test]
fn d1_d7_d9_environment_change_retired_row_and_second_rename_commit_first() {
    // D9: starting a second rename commits the open one by blur before opening the new field.
    let model = assert_second_rename_commits_first();

    // D1: new environment closes open rename and clears in-flight locks.
    let (model, env_effects) = model.on_environment_changed();
    assert!(!model.is_open());
    assert!(!model.is_in_flight("t1"));
    assert_eq!(env_effects, vec![close_effect(false)]);

    // D7: retiring a row closes its open sidebar rename field.
    let (model, _) = start_open(model, "t1", RenameTarget::SidebarRow, "Old");
    let (model, retired_effects) = model.on_catalog_changed(&retired_catalog("t1", "Old"));
    assert!(!model.is_open());
    assert_eq!(retired_effects, vec![close_effect(false)]);
}

#[test]
fn b49_e21_losing_scope_while_open_closes_without_commit() {
    let (model, _) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        "Old",
    );
    let model = model.set_draft("Changed");
    let (model, effects) = model.on_scope_changed(false);
    assert!(!model.is_open());
    assert_eq!(
        effects,
        vec![RenameEffect::CloseField {
            restore_row_focus: false
        }]
    );
}

#[test]
fn debug_formatting_redacts_thread_titles() {
    let secret = "sensitive-thread-title";
    let (model, effects) = start_open(
        ThreadRenameModel::new(),
        "t1",
        RenameTarget::SidebarRow,
        secret,
    );
    assert!(!format!("{model:?}").contains(secret));
    assert!(!format!("{effects:?}").contains(secret));
    let model = model.set_draft("another-secret-title");
    assert!(!format!("{model:?}").contains("another-secret-title"));
    let (_model, commit_effects) =
        model.on_key(RenameKey::Enter, false, false, true, true, id_ok("cmd-1"));
    assert!(!format!("{commit_effects:?}").contains("another-secret-title"));
}
