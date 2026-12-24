use std::sync::Arc;

use jiff::Timestamp;
use raktar_client::CatalogPhase;

use super::{
    DeleteEffect, ThreadDeleteModel, next_route_after_delete, pick_next_thread_after_delete,
};
use crate::catalog_data::{CatalogData, ThreadRow};
use crate::route_view::Route;
use crate::thread_actions_texts::DELETE_DISCONNECTED_NOTICE_ID;

fn ts(value: &str) -> Timestamp {
    value.parse().expect("timestamp")
}

fn row(
    thread_id: &str,
    project_id: &str,
    created: &str,
    last_person: Option<&str>,
    retired: bool,
) -> ThreadRow {
    ThreadRow {
        thread_id: thread_id.to_string(),
        project_id: project_id.to_string(),
        title: format!("Title {thread_id}"),
        retired,
        created_at: Some(ts(created)),
        last_person_message_at: last_person.map(ts),
        ..ThreadRow::default()
    }
}

fn catalog(phase: CatalogPhase, rows: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(rows),
    }
}

fn thread_route(id: &str) -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: id.to_string(),
    }
}

fn id_ok(value: &str) -> impl FnOnce() -> Result<String, String> + '_ {
    move || Ok(value.to_string())
}

#[test]
fn b27_a20_next_thread_picks_latest_person_message_then_creation_then_greater_id_excluding_retired()
{
    let data = catalog(
        CatalogPhase::Live,
        vec![
            row(
                "t-oldest",
                "p1",
                "2027-01-01T00:00:00Z",
                Some("2027-01-05T00:00:00Z"),
                false,
            ),
            row("t-middle", "p1", "2027-01-02T00:00:00Z", None, false),
            row("t-newest", "p1", "2027-01-03T00:00:00Z", None, false),
            row(
                "t-retired",
                "p1",
                "2027-01-06T00:00:00Z",
                Some("2027-01-09T00:00:00Z"),
                true,
            ),
            row(
                "t-other-proj",
                "p2",
                "2027-01-06T00:00:00Z",
                Some("2027-01-10T00:00:00Z"),
                false,
            ),
        ],
    );
    assert_eq!(
        pick_next_thread_after_delete("t-newest", "p1", &data),
        Some("t-oldest".to_string())
    );

    let tie = catalog(
        CatalogPhase::Live,
        vec![
            row("t-a", "p1", "2027-01-02T00:00:00Z", None, false),
            row("t-z", "p1", "2027-01-02T00:00:00Z", None, false),
            row("t-del", "p1", "2027-01-03T00:00:00Z", None, false),
        ],
    );
    assert_eq!(
        pick_next_thread_after_delete("t-del", "p1", &tie),
        Some("t-z".to_string())
    );

    let last_one = catalog(
        CatalogPhase::Live,
        vec![row("t-only", "p1", "2027-01-01T00:00:00Z", None, false)],
    );
    assert_eq!(
        next_route_after_delete("t-only", "env-1", "p1", &last_one),
        Route::Home
    );
}

#[test]
fn b25_e6_a18_confirm_on_cancel_and_confirm_off_immediate_delete() {
    let (model, open) = ThreadDeleteModel::new().request_delete(
        "t1",
        "env-1",
        "p1",
        "My Thread",
        true,
        true,
        true,
        id_ok("cmd-1"),
    );
    assert!(model.is_confirming());
    assert!(matches!(
        open.as_slice(),
        [DeleteEffect::OpenDialog { text, .. }]
            if text.contains("My Thread") && text.contains("history")
    ));

    let (model, cancel) = model.cancel_dialog();
    assert!(!model.is_confirming());
    assert_eq!(model.in_flight_count(), 0);
    assert_eq!(cancel, vec![DeleteEffect::CloseDialog]);

    let (model, immediate) = model.request_delete(
        "t1",
        "env-1",
        "p1",
        "My Thread",
        true,
        true,
        false,
        id_ok("cmd-2"),
    );
    assert!(!model.is_confirming());
    assert!(model.is_own_delete("t1"));
    assert_eq!(
        immediate,
        vec![DeleteEffect::SendDelete {
            command_id: "cmd-2".to_string(),
            thread_id: "t1".to_string(),
        }]
    );
}

#[test]
fn b26_single_delete_command_per_thread_and_no_command_when_disconnected_or_no_scope() {
    let (model, no_scope) = ThreadDeleteModel::new().request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        false,
        true,
        false,
        id_ok("cmd-no"),
    );
    assert!(no_scope.is_empty());

    let (model, offline) = model.request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        true,
        false,
        false,
        id_ok("cmd-off"),
    );
    assert!(matches!(
        offline.as_slice(),
        [DeleteEffect::ShowError { id, .. }] if id == DELETE_DISCONNECTED_NOTICE_ID
    ));
    assert_eq!(model.in_flight_count(), 0);

    let (model, first) = model.request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        true,
        true,
        false,
        id_ok("cmd-1"),
    );
    assert_eq!(first.len(), 1);
    let (model, second) = model.request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        true,
        true,
        false,
        id_ok("cmd-2"),
    );
    assert!(second.is_empty());
    assert_eq!(model.in_flight_count(), 1);
}

#[test]
fn b27_catalog_before_reply_and_missing_reply_still_open_next_thread_once() {
    let before = catalog(
        CatalogPhase::Live,
        vec![
            row("t1", "p1", "2027-01-03T00:00:00Z", None, false),
            row(
                "t2",
                "p1",
                "2027-01-01T00:00:00Z",
                Some("2027-01-04T00:00:00Z"),
                false,
            ),
        ],
    );
    let after = catalog(
        CatalogPhase::Live,
        vec![row(
            "t2",
            "p1",
            "2027-01-01T00:00:00Z",
            Some("2027-01-04T00:00:00Z"),
            false,
        )],
    );
    let (model, _) =
        ThreadDeleteModel::new().on_catalog_changed(&before, &thread_route("t1"), "env-1");
    let (model, _) = model.request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        true,
        true,
        false,
        id_ok("cmd-1"),
    );

    let (model, cat_effects) = model.on_catalog_changed(&after, &thread_route("t1"), "env-1");
    assert!(cat_effects.contains(&DeleteEffect::ClearSavedText {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    }));
    assert!(cat_effects.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));

    // Late transport error after catalog already proved deletion shows no false error notice.
    let (model, late_err) = model.on_command_finished(
        "cmd-1",
        Err("connection dropped".to_string()),
        &thread_route("t2"),
        &after,
    );
    assert!(late_err.is_empty());
    assert_eq!(model.in_flight_count(), 0);
}

#[test]
fn b27_non_open_or_navigated_away_delete_changes_no_route() {
    let data = catalog(
        CatalogPhase::Live,
        vec![
            row("t1", "p1", "2027-01-02T00:00:00Z", None, false),
            row("t2", "p1", "2027-01-01T00:00:00Z", None, false),
        ],
    );
    let (model, _) = ThreadDeleteModel::new().request_delete(
        "t1",
        "env-1",
        "p1",
        "One",
        true,
        true,
        false,
        id_ok("cmd-1"),
    );
    let (_model, effects) = model.on_command_finished("cmd-1", Ok(10), &thread_route("t2"), &data);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, DeleteEffect::ReplaceRoute(_)))
    );
    assert!(effects.contains(&DeleteEffect::ClearSavedText {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    }));
}

#[test]
fn b28_b29_14_b166_failed_delete_keeps_row_and_remote_delete_clears_text_only_on_live_or_deleted() {
    let before = catalog(
        CatalogPhase::Live,
        vec![row("t1", "p1", "2027-01-01T00:00:00Z", None, false)],
    );
    let held_empty = catalog(CatalogPhase::Held, Vec::new());
    let live_empty = catalog(CatalogPhase::Live, Vec::new());

    let (model, _) =
        ThreadDeleteModel::new().on_catalog_changed(&before, &thread_route("t1"), "env-1");
    let (model, held_effects) = model.on_catalog_changed(&held_empty, &thread_route("t1"), "env-1");
    assert!(held_effects.is_empty());

    let (model, live_effects) = model.on_catalog_changed(&live_empty, &thread_route("t1"), "env-1");
    assert_eq!(
        live_effects,
        vec![DeleteEffect::ClearSavedText {
            environment_id: "env-1".to_string(),
            thread_id: "t1".to_string(),
        }]
    );
    assert!(
        !live_effects
            .iter()
            .any(|effect| matches!(effect, DeleteEffect::ReplaceRoute(_)))
    );

    let (model, _) = model.request_delete(
        "t2",
        "env-1",
        "p1",
        "Two",
        true,
        true,
        false,
        id_ok("cmd-fail"),
    );
    let (model, fail_effects) = model.on_command_finished(
        "cmd-fail",
        Err("server error".to_string()),
        &thread_route("t2"),
        &before,
    );
    assert_eq!(model.in_flight_count(), 0);
    assert!(matches!(
        fail_effects.as_slice(),
        [DeleteEffect::ShowError { text, .. }] if text.contains("server error")
    ));
}

#[test]
fn debug_formatting_redacts_thread_title() {
    let secret = "secret-delete-title";
    let (model, effects) = ThreadDeleteModel::new().request_delete(
        "t1",
        "env-1",
        "p1",
        secret,
        true,
        true,
        true,
        id_ok("cmd-1"),
    );
    assert!(!format!("{model:?}").contains(secret));
    assert!(!format!("{effects:?}").contains(secret));
}
