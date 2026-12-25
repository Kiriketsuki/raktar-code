use std::sync::Arc;

use jiff::Timestamp;
use raktar_client::CatalogPhase;

use super::{
    DeleteCommandOutcome, DeleteEffect, ThreadDeleteModel, next_route_after_delete,
    pick_next_thread_after_delete,
};
use crate::catalog_data::{CatalogData, ThreadRow};
use crate::route_view::Route;
use crate::thread_actions_texts::{
    DELETE_DISCONNECTED_NOTICE_ID, DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX,
    DELETE_OUTCOME_UNKNOWN_NOTICE_TEXT,
};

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

fn delete_req(
    model: ThreadDeleteModel,
    thread_id: &str,
    can_operate: bool,
    connected: bool,
    confirm: bool,
    cmd: &str,
) -> (ThreadDeleteModel, Vec<DeleteEffect>) {
    model.request_delete(
        thread_id,
        "env-1",
        "p1",
        "One",
        can_operate,
        connected,
        confirm,
        id_ok(cmd),
    )
}

fn has_replace_route(effects: &[DeleteEffect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, DeleteEffect::ReplaceRoute(_)))
}

fn live_row(id: &str, project_id: &str, created: &str, last_person: Option<&str>) -> ThreadRow {
    row(id, project_id, created, last_person, false)
}

fn pick_order_catalog() -> CatalogData {
    let t1 = live_row(
        "t-oldest",
        "p1",
        "2027-01-01T00:00:00Z",
        Some("2027-01-05T00:00:00Z"),
    );
    let t2 = live_row("t-middle", "p1", "2027-01-02T00:00:00Z", None);
    let t_third = live_row("t-newest", "p1", "2027-01-03T00:00:00Z", None);
    let retired = row(
        "t-retired",
        "p1",
        "2027-01-06T00:00:00Z",
        Some("2027-01-09T00:00:00Z"),
        true,
    );
    let other = live_row(
        "t-other-proj",
        "p2",
        "2027-01-06T00:00:00Z",
        Some("2027-01-10T00:00:00Z"),
    );
    catalog(CatalogPhase::Live, vec![t1, t2, t_third, retired, other])
}

#[test]
fn b27_a20_next_thread_picks_latest_person_message_then_creation_then_greater_id_excluding_retired()
{
    let data = pick_order_catalog();
    assert_eq!(
        pick_next_thread_after_delete("t-newest", "p1", &data),
        Some("t-oldest".to_string())
    );
    let tie = catalog(
        CatalogPhase::Live,
        vec![
            live_row("t-a", "p1", "2027-01-02T00:00:00Z", None),
            live_row("t-z", "p1", "2027-01-02T00:00:00Z", None),
            live_row("t-del", "p1", "2027-01-03T00:00:00Z", None),
        ],
    );
    assert_eq!(
        pick_next_thread_after_delete("t-del", "p1", &tie),
        Some("t-z".to_string())
    );
    let last_one = catalog(
        CatalogPhase::Live,
        vec![live_row("t-only", "p1", "2027-01-01T00:00:00Z", None)],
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
    assert!(model.is_own_delete("env-1", "t1"));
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
    let (model, no_scope) =
        delete_req(ThreadDeleteModel::new(), "t1", false, true, false, "cmd-no");
    assert!(no_scope.is_empty());

    let (model, offline) = delete_req(model, "t1", true, false, false, "cmd-off");
    assert!(matches!(
        offline.as_slice(),
        [DeleteEffect::ShowError { id, .. }] if id == DELETE_DISCONNECTED_NOTICE_ID
    ));
    assert_eq!(model.in_flight_count(), 0);

    let (model, first) = delete_req(model, "t1", true, true, false, "cmd-1");
    assert_eq!(first.len(), 1);
    let (model, second) = delete_req(model, "t1", true, true, false, "cmd-2");
    assert!(second.is_empty());
    assert_eq!(model.in_flight_count(), 1);
}

#[test]
fn b27_catalog_before_reply_and_missing_reply_still_open_next_thread_once() {
    let t2 = live_row(
        "t2",
        "p1",
        "2027-01-01T00:00:00Z",
        Some("2027-01-04T00:00:00Z"),
    );
    let before = catalog(
        CatalogPhase::Live,
        vec![
            live_row("t1", "p1", "2027-01-03T00:00:00Z", None),
            t2.clone(),
        ],
    );
    let after = catalog(CatalogPhase::Live, vec![t2]);
    let (model, _) =
        ThreadDeleteModel::new().on_catalog_changed(&before, &thread_route("t1"), "env-1");
    let (model, _) = delete_req(model, "t1", true, true, false, "cmd-1");

    let (model, cat_effects) =
        model.on_threads_deleted(&["t1".to_string()], "env-1", &thread_route("t1"), &after);
    assert!(cat_effects.contains(&DeleteEffect::ClearSavedText {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    }));
    assert!(cat_effects.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));

    // Late transport error after catalog already proved deletion shows no false error notice.
    let (model, late_err) = model.on_command_finished(
        "cmd-1",
        DeleteCommandOutcome::OutcomeUnknown,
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
    let (_model, effects) = model.on_command_finished(
        "cmd-1",
        DeleteCommandOutcome::Accepted(10),
        &thread_route("t2"),
        &data,
    );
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
fn b28_b29_14_b166_failed_delete_keeps_row_and_archive_keeps_text_while_explicit_delete_clears() {
    let before = catalog(
        CatalogPhase::Live,
        vec![live_row("t1", "p1", "2027-01-01T00:00:00Z", None)],
    );
    let held_empty = catalog(CatalogPhase::Held, Vec::new());
    let live_empty = catalog(CatalogPhase::Live, Vec::new());
    let r1 = thread_route("t1");
    let (model, _) = ThreadDeleteModel::new().on_catalog_changed(&before, &r1, "env-1");
    let (model, held_eff) = model.on_catalog_changed(&held_empty, &r1, "env-1");
    assert!(held_eff.is_empty());
    let (model, arch_eff) = model.on_catalog_changed(&live_empty, &r1, "env-1");
    assert!(arch_eff.is_empty());

    let (model, del_eff) = model.on_threads_deleted(&["t1".to_string()], "env-1", &r1, &live_empty);
    assert_eq!(clear_text_count(&del_eff), 1);
    assert!(!has_replace_route(&del_eff));
    let (model, dup_eff) = model.on_threads_deleted(&["t1".to_string()], "env-1", &r1, &live_empty);
    assert!(dup_eff.is_empty());

    let (model, _) = delete_req(model, "t2", true, true, false, "cmd-fail");
    let refused = DeleteCommandOutcome::Refused {
        reason: "server error".to_string(),
        unknown_thread: false,
    };
    let (model, fail_eff) =
        model.on_command_finished("cmd-fail", refused, &thread_route("t2"), &before);
    assert_eq!(model.in_flight_count(), 0);
    assert!(
        matches!(fail_eff.as_slice(), [DeleteEffect::ShowError { text, .. }] if text.contains("server error"))
    );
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

#[test]
fn d1_environment_identity_change_closes_dialog_and_clears_delete_state() {
    let live = catalog(
        CatalogPhase::Live,
        vec![live_row("t1", "p1", "2027-01-01T00:00:00Z", None)],
    );
    let (model, _) =
        ThreadDeleteModel::new().on_catalog_changed(&live, &thread_route("t1"), "env-1");
    let (model, _) = delete_req(model, "t1", true, true, true, "cmd-1");
    assert!(model.is_confirming());

    let (model, env_effects) = model.on_environment_changed();
    assert!(!model.is_confirming());
    assert_eq!(model.in_flight_count(), 0);
    assert_eq!(env_effects, vec![DeleteEffect::CloseDialog]);

    // Confirming after environment change sends nothing for the old thread.
    let (model, confirm_effects) = model.confirm_dialog(true, true, id_ok("cmd-never"));
    assert!(confirm_effects.is_empty());
    assert_eq!(model.in_flight_count(), 0);

    // Keying by (environment_id, thread_id): route in env-2 never matches own delete in env-1.
    let (model, _) = delete_req(model, "t1", true, true, false, "cmd-env1");
    let env2_route = Route::Thread {
        environment_id: "env-2".to_string(),
        thread_id: "t1".to_string(),
    };
    let (_model, effects) = model.on_command_finished(
        "cmd-env1",
        DeleteCommandOutcome::Accepted(9),
        &env2_route,
        &live,
    );
    assert!(!has_replace_route(&effects));
}

fn clear_text_count(effects: &[DeleteEffect]) -> usize {
    effects
        .iter()
        .filter(|e| matches!(e, DeleteEffect::ClearSavedText { .. }))
        .count()
}

fn k1_two_rows() -> (CatalogData, CatalogData) {
    let t2 = live_row("t2", "p1", "2027-01-01T00:00:00Z", None);
    let both = catalog(
        CatalogPhase::Live,
        vec![
            live_row("t1", "p1", "2027-01-02T00:00:00Z", None),
            t2.clone(),
        ],
    );
    (both, catalog(CatalogPhase::Live, vec![t2]))
}

#[test]
fn k1_unknown_answer_leaves_in_flight_and_settles_on_later_removal() {
    let (both, only_t2) = k1_two_rows();
    let r1 = thread_route("t1");
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-1");
    let (model, unk) =
        model.on_command_finished("cmd-1", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    assert!(model.in_flight_count() == 0 && model.has_unknown_delete("env-1", "t1"));
    assert!(
        matches!(unk.as_slice(), [DeleteEffect::ShowWarning { text, .. }] if text == DELETE_OUTCOME_UNKNOWN_NOTICE_TEXT)
    );

    let (model, old_cat) = model.on_catalog_changed(&both, &r1, "env-1");
    assert!(old_cat.is_empty() && model.has_unknown_delete("env-1", "t1"));

    let (model, gone) = model.on_catalog_changed(&only_t2, &r1, "env-1");
    assert!(!model.has_unknown_delete("env-1", "t1") && clear_text_count(&gone) == 0);
    assert!(gone.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));
    assert!(
        !gone
            .iter()
            .any(|e| matches!(e, DeleteEffect::ShowError { .. }))
    );

    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-rem");
    let (model, _) =
        model.on_command_finished("cmd-rem", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    let (model, rem) = model.on_threads_deleted(&["t1".to_string()], "env-1", &r1, &both);
    assert!(!model.has_unknown_delete("env-1", "t1") && clear_text_count(&rem) == 1);
    assert!(rem.contains(&DeleteEffect::DismissNotice {
        id: format!("{DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX}t1"),
    }));
    assert!(rem.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));
}

#[test]
fn k1_second_try_unknown_thread_counts_as_accepted_and_accepted_stays_clean() {
    let (both, _) = k1_two_rows();
    let r1 = thread_route("t1");
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-ok");
    let (model, ok_eff) =
        model.on_command_finished("cmd-ok", DeleteCommandOutcome::Accepted(5), &r1, &both);
    assert!(
        model.in_flight_count() == 0
            && ok_eff.contains(&DeleteEffect::ReplaceRoute(thread_route("t2")))
    );
    let (_model, stale_cat) = model.on_catalog_changed(&both, &thread_route("t2"), "env-1");
    assert!(stale_cat.is_empty());

    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-u1");
    let (model, _) =
        model.on_command_finished("cmd-u1", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    let (model, retry) = delete_req(model, "t1", true, true, false, "cmd-u2");
    assert!(!model.has_unknown_delete("env-1", "t1"));
    assert!(retry.contains(&DeleteEffect::DismissNotice {
        id: format!("{DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX}t1"),
    }));
    assert!(retry.contains(&DeleteEffect::SendDelete {
        command_id: "cmd-u2".to_string(),
        thread_id: "t1".to_string(),
    }));
    let not_found = DeleteCommandOutcome::Refused {
        reason: "the thread no longer exists".to_string(),
        unknown_thread: true,
    };
    let (model, eff) = model.on_command_finished("cmd-u2", not_found, &r1, &both);
    assert!(model.in_flight_count() == 0 && clear_text_count(&eff) == 1);
    assert!(eff.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));
    assert!(
        !eff.iter()
            .any(|e| matches!(e, DeleteEffect::ShowError { .. }))
    );

    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-e");
    let (model, _) =
        model.on_command_finished("cmd-e", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    let (model, _) = model.on_environment_changed();
    assert!(!model.has_unknown_delete("env-1", "t1"));
}

#[test]
fn d7_retiring_thread_closes_delete_dialog_and_keeps_saved_text() {
    let active = catalog(
        CatalogPhase::Live,
        vec![row("t1", "p1", "2027-01-01T00:00:00Z", None, false)],
    );
    let retired = catalog(
        CatalogPhase::Live,
        vec![row("t1", "p1", "2027-01-01T00:00:00Z", None, true)],
    );
    let (model, _) =
        ThreadDeleteModel::new().on_catalog_changed(&active, &thread_route("t1"), "env-1");
    let (model, _) =
        model.request_delete("t1", "env-1", "p1", "One", true, true, true, id_ok("cmd-1"));
    assert!(model.is_confirming());

    let (model, effects) = model.on_catalog_changed(&retired, &thread_route("t1"), "env-1");
    assert!(!model.is_confirming());
    assert_eq!(effects, vec![DeleteEffect::CloseDialog]);
}

#[test]
fn d14_b27_missing_times_equal_times_and_own_project_exclusion() {
    let bare = |id: &str, project: &str| ThreadRow {
        thread_id: id.to_string(),
        project_id: project.to_string(),
        ..ThreadRow::default()
    };
    let missing = catalog(
        CatalogPhase::Live,
        vec![bare("t1", "p1"), bare("a", "p1"), bare("z", "p1")],
    );
    assert_eq!(
        pick_next_thread_after_delete("t1", "p1", &missing).as_deref(),
        Some("z")
    );
    let equal = catalog(
        CatalogPhase::Live,
        vec![
            live_row("t1", "p1", "2027-01-01T00:00:00Z", None),
            live_row("m", "p1", "2027-01-01T00:00:00Z", None),
            live_row("q", "p1", "2027-01-01T00:00:00Z", None),
        ],
    );
    assert_eq!(
        pick_next_thread_after_delete("t1", "p1", &equal).as_deref(),
        Some("q")
    );
    let other = catalog(
        CatalogPhase::Live,
        vec![
            live_row("t1", "p1", "2027-01-01T00:00:00Z", None),
            live_row("t2", "p2", "2027-01-09T00:00:00Z", None),
        ],
    );
    assert_eq!(pick_next_thread_after_delete("t1", "p1", &other), None);
}

#[test]
fn q5_s3_archive_during_delete_and_after_unknown_keeps_text_and_ignores_late_error() {
    let (both, only_t2) = k1_two_rows();
    let r1 = thread_route("t1");
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-a");
    let (model, arch_eff) = model.on_catalog_changed(&only_t2, &r1, "env-1");
    assert!(arch_eff.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));
    assert_eq!(clear_text_count(&arch_eff), 0);

    // S3: late refusal or unknown answer after row left catalog shows no notice and keeps text.
    let refused = DeleteCommandOutcome::Refused {
        reason: "archived conflict".to_string(),
        unknown_thread: false,
    };
    let (_model, ref_eff) =
        model.on_command_finished("cmd-a", refused, &thread_route("t2"), &only_t2);
    assert!(ref_eff.is_empty());

    // Accepted after row left catalog still clears saved text because known_deleted was false.
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-ok");
    let (model, _) = model.on_catalog_changed(&only_t2, &r1, "env-1");
    let (_model, acc_eff) = model.on_command_finished(
        "cmd-ok",
        DeleteCommandOutcome::Accepted(7),
        &thread_route("t2"),
        &only_t2,
    );
    assert_eq!(clear_text_count(&acc_eff), 1);
    assert!(!has_replace_route(&acc_eff));

    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-b");
    let (model, _) =
        model.on_command_finished("cmd-b", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    let (model, arch_unk) = model.on_catalog_changed(&only_t2, &r1, "env-1");
    assert!(!model.has_unknown_delete("env-1", "t1"));
    assert!(arch_unk.contains(&DeleteEffect::ReplaceRoute(thread_route("t2"))));
    assert_eq!(clear_text_count(&arch_unk), 0);
}

#[test]
fn q6_q7_q10_permanent_cleared_and_refused_second_try_is_not_own_delete() {
    let (both, only_t2) = k1_two_rows();
    let r1 = thread_route("t1");
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-1");
    let (model, _) =
        model.on_command_finished("cmd-1", DeleteCommandOutcome::Accepted(5), &r1, &both);
    // Q7: stale catalog with t1 still does not reset cleared_threads in the same environment.
    let (model, _) = model.on_catalog_changed(&both, &thread_route("t2"), "env-1");
    let (_model, dup) = model.on_threads_deleted(&["t1".to_string()], "env-1", &r1, &only_t2);
    assert_eq!(clear_text_count(&dup), 0);

    // Q10: refused second try drops own-delete state so a later removal is remote, not B27.
    let (model, _) = delete_req(ThreadDeleteModel::new(), "t1", true, true, false, "cmd-u1");
    let (model, _) =
        model.on_command_finished("cmd-u1", DeleteCommandOutcome::OutcomeUnknown, &r1, &both);
    let (model, retry) = delete_req(model, "t1", true, true, false, "cmd-u2");
    assert!(retry.contains(&DeleteEffect::DismissNotice {
        id: format!("{DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX}t1"),
    }));
    let refused = DeleteCommandOutcome::Refused {
        reason: "denied".to_string(),
        unknown_thread: false,
    };
    let (model, ref_eff) = model.on_command_finished("cmd-u2", refused, &r1, &both);
    assert!(!model.is_own_delete("env-1", "t1"));
    assert!(
        ref_eff
            .iter()
            .any(|e| matches!(e, DeleteEffect::ShowError { .. }))
    );
    let (_model, rem) = model.on_threads_deleted(&["t1".to_string()], "env-1", &r1, &only_t2);
    assert!(!has_replace_route(&rem) && clear_text_count(&rem) == 1);
}
