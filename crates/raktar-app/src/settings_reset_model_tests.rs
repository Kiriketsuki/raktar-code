//! Tests for the rejected settings file notice and reset view model.

use raktar_client::{ClientError, FailureReason};
use raktar_wire::{
    ErrorPayload, ErrorTag, PAYLOAD_FIELD_REASON, PAYLOAD_FIELD_REQUIRED_SCOPE,
    SETTINGS_FILE_NOT_REJECTED, SETTINGS_FILE_REJECTED, Scope,
};
use serde_json::{Map, Value, json};

use super::*;
use crate::client_ids::IdError;
use crate::notices::NoticeKind;
use crate::settings_reset_texts::{
    RESET_ALREADY_CLEAR_NOTICE, RESET_CONTROL_LABEL, RESET_DIALOG_BUSY_LABEL,
    RESET_DIALOG_CONFIRM_LABEL, RESET_DIALOG_TEXT, RESET_DIALOG_TITLE, RESET_SUCCESS_NOTICE,
    SETTINGS_REJECTED_NOTICE_ID, SETTINGS_REJECTED_NOTICE_TEXT, SETTINGS_RESET_ACTION_ID,
    SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID, SETTINGS_RESET_FAILED_NOTICE_ID,
    SETTINGS_RESET_ID_FAILED_NOTICE_ID, SETTINGS_RESET_SUCCESS_NOTICE_ID, id_failure_notice,
    reset_failed_notice, reset_failed_reason,
};

const FIXED_ID: &str = "abc123";
const FIXED_COMMAND_ID: &str = "command-abc123";
const STALE_COMMAND_ID: &str = "command-stale";
const SECRET_MARKER: &str = "secret-value-do-not-show";

fn fixed_id_source() -> impl FnMut() -> Result<String, IdError> {
    || Ok(FIXED_ID.to_string())
}

fn failing_id_source(error: IdError) -> impl FnMut() -> Result<String, IdError> {
    move || Err(error)
}

fn model_with_problem(text: &str) -> SettingsResetModel {
    let (model, _) = SettingsResetModel::new().apply(
        SettingsResetEvent::EnvironmentLive {
            problem: Some(text.to_string()),
        },
        &mut fixed_id_source(),
    );
    model
}

fn model_with_open_dialog(text: &str) -> SettingsResetModel {
    let (model, _) =
        model_with_problem(text).apply(SettingsResetEvent::ResetRequested, &mut fixed_id_source());
    model
}

fn model_while_resetting(text: &str) -> (SettingsResetModel, String) {
    let (model, actions) = model_with_open_dialog(text)
        .apply(SettingsResetEvent::DialogConfirmed, &mut fixed_id_source());
    let command_id = actions
        .into_iter()
        .find_map(|action| match action {
            SettingsResetAction::SendReset { command_id } => Some(command_id),
            _ => None,
        })
        .expect("send reset action");
    (model, command_id)
}

fn refusal_error(tag: ErrorTag, reason: Option<&str>, message: &str) -> ClientError {
    let mut details = Map::new();
    if let Some(reason_text) = reason {
        details.insert(PAYLOAD_FIELD_REASON.to_string(), Value::from(reason_text));
    }
    let payload = ErrorPayload::new(tag, message).with_details(details);
    ClientError::server(payload)
}

fn scope_denied_error(scope: Scope) -> ClientError {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
        Value::from(scope.as_str()),
    );
    let payload = ErrorPayload::new(ErrorTag::ScopeDenied, SECRET_MARKER).with_details(details);
    ClientError::server(payload)
}

fn assert_near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 0.001,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn b163_b164_read_settings_file_problem_parses_rejected_problem_and_fallback() {
    let custom = json!({
        "problem": {
            "kind": SETTINGS_FILE_REJECTED,
            "message": "  Stored settings are invalid.  "
        }
    });
    assert_eq!(
        read_settings_file_problem(&custom).as_deref(),
        Some("Stored settings are invalid.")
    );

    let blank = json!({
        "problem": {
            "kind": SETTINGS_FILE_REJECTED,
            "message": "   "
        }
    });
    assert_eq!(
        read_settings_file_problem(&blank).as_deref(),
        Some(SETTINGS_REJECTED_NOTICE_TEXT)
    );

    let missing_message = json!({
        "problem": { "kind": SETTINGS_FILE_REJECTED }
    });
    assert_eq!(
        read_settings_file_problem(&missing_message).as_deref(),
        Some(SETTINGS_REJECTED_NOTICE_TEXT)
    );

    let other_kind = json!({
        "problem": {
            "kind": "other-problem",
            "message": "Ignore this."
        }
    });
    assert_eq!(read_settings_file_problem(&other_kind), None);
    assert_eq!(read_settings_file_problem(&json!({})), None);
    assert_eq!(
        read_settings_file_problem(&json!({ "problem": true })),
        None
    );
}

fn assert_problem_notice(actions: &[SettingsResetAction], text: &str) {
    assert_eq!(
        actions,
        &[SettingsResetAction::ShowProblemNotice {
            id: SETTINGS_REJECTED_NOTICE_ID,
            text: text.to_string(),
            action_id: SETTINGS_RESET_ACTION_ID,
            action_label: RESET_CONTROL_LABEL,
        }]
    );
}

#[test]
fn a45_b164_notice_shows_once_skips_reconnect_removes_on_clear_and_reappears_later() {
    let mut ids = fixed_id_source();
    let problem = Some(SETTINGS_REJECTED_NOTICE_TEXT.to_string());
    let (model, first_actions) = SettingsResetModel::new().apply(
        SettingsResetEvent::EnvironmentLive {
            problem: problem.clone(),
        },
        &mut ids,
    );
    assert!(model.problem_active() && model.notice_visible());
    assert_problem_notice(&first_actions, SETTINGS_REJECTED_NOTICE_TEXT);

    let (model, reconnect_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive {
            problem: Some("Updated problem text.".to_string()),
        },
        &mut ids,
    );
    assert!(reconnect_actions.is_empty());
    assert_eq!(model.problem_text(), Some("Updated problem text."));

    let (model, clear_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive { problem: None },
        &mut ids,
    );
    assert!(!model.problem_active() && !model.notice_visible());
    assert_eq!(
        clear_actions,
        vec![SettingsResetAction::RemoveProblemNotice {
            id: SETTINGS_REJECTED_NOTICE_ID,
        }]
    );

    let (model, repeat_actions) =
        model.apply(SettingsResetEvent::EnvironmentLive { problem }, &mut ids);
    assert!(model.notice_visible());
    assert_problem_notice(&repeat_actions, SETTINGS_REJECTED_NOTICE_TEXT);
}

#[test]
fn a45_b164_closed_notice_stays_hidden_on_reconnect_until_problem_clears() {
    let mut ids = fixed_id_source();
    let model = model_with_problem(SETTINGS_REJECTED_NOTICE_TEXT);

    let (model, close_actions) = model.apply(SettingsResetEvent::NoticeClosed, &mut ids);
    assert!(close_actions.is_empty());
    assert!(model.problem_active());
    assert!(!model.notice_visible());

    let (model, reconnect_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive {
            problem: Some(SETTINGS_REJECTED_NOTICE_TEXT.to_string()),
        },
        &mut ids,
    );
    assert!(reconnect_actions.is_empty());
    assert!(!model.notice_visible());

    let (model, clear_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive { problem: None },
        &mut ids,
    );
    assert!(clear_actions.is_empty());

    let (model, next_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive {
            problem: Some(SETTINGS_REJECTED_NOTICE_TEXT.to_string()),
        },
        &mut ids,
    );
    assert!(model.notice_visible());
    assert_eq!(next_actions.len(), 1);
}

#[test]
fn a49_b185_b212_providers_banner_follows_connection_and_local_environment() {
    let empty = SettingsResetModel::new();
    assert_eq!(empty.providers_banner(true, true), None);
    assert_eq!(empty.providers_banner(false, true), None);

    let model = model_with_problem(SETTINGS_REJECTED_NOTICE_TEXT);
    assert_eq!(model.providers_banner(false, true), None);
    assert_eq!(model.providers_banner(false, false), None);

    assert_eq!(
        model.providers_banner(true, true),
        Some(SettingsProblemBanner {
            text: SETTINGS_REJECTED_NOTICE_TEXT.to_string(),
            show_reset_control: true,
        })
    );
    assert_eq!(
        model.providers_banner(true, false),
        Some(SettingsProblemBanner {
            text: SETTINGS_REJECTED_NOTICE_TEXT.to_string(),
            show_reset_control: false,
        })
    );
}

#[test]
fn a49_b186_dialog_text_and_cancel_sends_no_command() {
    let mut ids = fixed_id_source();
    let (closed_model, ignored) =
        SettingsResetModel::new().apply(SettingsResetEvent::ResetRequested, &mut ids);
    assert_eq!(closed_model.dialog_state(), ResetDialogState::Closed);
    assert!(ignored.is_empty());

    let model = model_with_problem(SETTINGS_REJECTED_NOTICE_TEXT);
    let (model, open_actions) = model.apply(SettingsResetEvent::ResetRequested, &mut ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Open);
    assert_eq!(
        open_actions,
        vec![SettingsResetAction::OpenDialog(ResetDialogContent {
            title: RESET_DIALOG_TITLE.to_string(),
            text: RESET_DIALOG_TEXT.to_string(),
            confirm_label: RESET_DIALOG_CONFIRM_LABEL.to_string(),
            busy_label: RESET_DIALOG_BUSY_LABEL.to_string(),
            busy: false,
        })]
    );

    let (model, repeat_open) = model.apply(SettingsResetEvent::ResetRequested, &mut ids);
    assert!(repeat_open.is_empty());

    let (model, cancel_actions) = model.apply(SettingsResetEvent::DialogCancelled, &mut ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert_eq!(cancel_actions, vec![SettingsResetAction::CloseDialog]);
}

#[test]
fn a49_b187_confirm_sets_busy_sends_once_and_success_closes_with_notice() {
    let mut ids = fixed_id_source();
    let model = model_with_open_dialog(SETTINGS_REJECTED_NOTICE_TEXT);

    let (model, confirm_actions) = model.apply(SettingsResetEvent::DialogConfirmed, &mut ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Resetting);
    assert_eq!(model.in_flight_command_id(), Some(FIXED_COMMAND_ID));
    assert_eq!(
        confirm_actions,
        vec![
            SettingsResetAction::SetDialogBusy(true),
            SettingsResetAction::SendReset {
                command_id: FIXED_COMMAND_ID.to_string(),
            },
        ]
    );

    let (model, double_press) = model.apply(SettingsResetEvent::DialogConfirmed, &mut ids);
    assert!(double_press.is_empty());
    let (model, cancel_while_busy) = model.apply(SettingsResetEvent::DialogCancelled, &mut ids);
    assert!(cancel_while_busy.is_empty());
    assert_eq!(model.dialog_state(), ResetDialogState::Resetting);

    let (model, reply_actions) = model.apply(
        SettingsResetEvent::ResetReply {
            command_id: FIXED_COMMAND_ID.to_string(),
            result: Ok(()),
        },
        &mut ids,
    );
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert!(!model.problem_active());
    assert!(!model.notice_visible());
    assert_eq!(model.in_flight_command_id(), None);
    assert_eq!(
        reply_actions,
        vec![
            SettingsResetAction::RemoveProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
            },
            SettingsResetAction::CloseDialog,
            SettingsResetAction::ShowStatusNotice {
                id: SETTINGS_RESET_SUCCESS_NOTICE_ID,
                kind: NoticeKind::Success,
                text: RESET_SUCCESS_NOTICE.to_string(),
                reason: None,
            },
        ]
    );
}

#[test]
fn a51_b184_b187_problem_cleared_closes_open_dialog_without_success_notice() {
    let mut ids = fixed_id_source();
    let model = model_with_open_dialog(SETTINGS_REJECTED_NOTICE_TEXT);

    let (model, actions) = model.apply(
        SettingsResetEvent::EnvironmentLive { problem: None },
        &mut ids,
    );
    assert!(!model.problem_active());
    assert!(!model.notice_visible());
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert_eq!(
        actions,
        vec![
            SettingsResetAction::RemoveProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
            },
            SettingsResetAction::CloseDialog,
        ]
    );
}

#[test]
fn a51_b187_problem_cleared_while_resetting_waits_for_reply() {
    let mut ids = fixed_id_source();
    let (model, command_id) = model_while_resetting(SETTINGS_REJECTED_NOTICE_TEXT);

    let (model, clear_actions) = model.apply(
        SettingsResetEvent::EnvironmentLive { problem: None },
        &mut ids,
    );
    assert!(!model.problem_active());
    assert!(!model.notice_visible());
    assert_eq!(model.dialog_state(), ResetDialogState::Resetting);
    assert_eq!(model.in_flight_command_id(), Some(command_id.as_str()));
    assert_eq!(
        clear_actions,
        vec![SettingsResetAction::RemoveProblemNotice {
            id: SETTINGS_REJECTED_NOTICE_ID,
        }]
    );

    let (model, reply_actions) = model.apply(
        SettingsResetEvent::ResetReply {
            command_id,
            result: Ok(()),
        },
        &mut ids,
    );
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert_eq!(model.in_flight_command_id(), None);
    assert_eq!(
        reply_actions,
        vec![
            SettingsResetAction::CloseDialog,
            SettingsResetAction::ShowStatusNotice {
                id: SETTINGS_RESET_SUCCESS_NOTICE_ID,
                kind: NoticeKind::Success,
                text: RESET_SUCCESS_NOTICE.to_string(),
                reason: None,
            },
        ]
    );
}

#[test]
fn a51_e25_not_rejected_conflict_closes_dialog_and_informs_person() {
    let mut ids = fixed_id_source();
    let not_rejected = refusal_error(
        ErrorTag::Conflict,
        Some(SETTINGS_FILE_NOT_REJECTED),
        SECRET_MARKER,
    );
    let other_conflict = refusal_error(ErrorTag::Conflict, Some("other"), "other conflict");
    let wrong_tag = refusal_error(
        ErrorTag::InvalidRequest,
        Some(SETTINGS_FILE_NOT_REJECTED),
        "wrong tag",
    );
    let transport = ClientError::transport(FailureReason::ConnectionBreak, "lost");

    assert!(is_not_rejected_error(&not_rejected));
    assert!(!is_not_rejected_error(&other_conflict));
    assert!(!is_not_rejected_error(&wrong_tag));
    assert!(!is_not_rejected_error(&transport));

    let (model, command_id) = model_while_resetting(SETTINGS_REJECTED_NOTICE_TEXT);
    let (model, actions) = model.apply(
        SettingsResetEvent::ResetReply {
            command_id,
            result: Err(not_rejected),
        },
        &mut ids,
    );
    assert!(!model.problem_active());
    assert!(!model.notice_visible());
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert_eq!(model.in_flight_command_id(), None);
    assert_eq!(
        actions,
        vec![
            SettingsResetAction::RemoveProblemNotice {
                id: SETTINGS_REJECTED_NOTICE_ID,
            },
            SettingsResetAction::CloseDialog,
            SettingsResetAction::ShowStatusNotice {
                id: SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID,
                kind: NoticeKind::Info,
                text: RESET_ALREADY_CLEAR_NOTICE.to_string(),
                reason: None,
            },
        ]
    );
}

fn send_reset_id(actions: Vec<SettingsResetAction>) -> String {
    actions
        .into_iter()
        .find_map(|action| match action {
            SettingsResetAction::SendReset { command_id } => Some(command_id),
            _ => None,
        })
        .expect("send reset action")
}

fn reply_event(command_id: String, result: Result<(), ClientError>) -> SettingsResetEvent {
    SettingsResetEvent::ResetReply { command_id, result }
}

fn error_notice(text: String, reason: &str) -> SettingsResetAction {
    SettingsResetAction::ShowStatusNotice {
        id: SETTINGS_RESET_FAILED_NOTICE_ID,
        kind: NoticeKind::Error,
        text,
        reason: Some(reason.to_string()),
    }
}

#[test]
fn a51_e26_b72_failure_shows_error_with_reason_keeps_notice_and_dialog_then_reconnect_clear_closes()
{
    let mut ids = fixed_id_source();
    let scope_err = scope_denied_error(Scope::SettingsUpdate);
    let scope_text = reset_failed_notice(&scope_err);
    let scope_reason = reset_failed_reason(&scope_err);
    assert!(!scope_text.contains(SECRET_MARKER) && !scope_reason.contains(SECRET_MARKER));
    assert!(scope_text.starts_with("The settings file could not be reset: "));

    let (model, command_id) = model_while_resetting(SETTINGS_REJECTED_NOTICE_TEXT);
    let commit_err = refusal_error(ErrorTag::InternalError, None, SECRET_MARKER);
    let expected_text = reset_failed_notice(&commit_err);
    let expected_reason = reset_failed_reason(&commit_err);
    assert!(!expected_text.contains(SECRET_MARKER) && !expected_reason.contains(SECRET_MARKER));
    let (model, fail_actions) = model.apply(reply_event(command_id, Err(commit_err)), &mut ids);
    assert!(model.problem_active() && model.notice_visible());
    assert_eq!(model.dialog_state(), ResetDialogState::Open);
    assert_eq!(
        fail_actions,
        vec![
            error_notice(expected_text, expected_reason),
            SettingsResetAction::SetDialogBusy(false)
        ]
    );

    let (model, retry_actions) = model.apply(SettingsResetEvent::DialogConfirmed, &mut ids);
    let lost_err = ClientError::transport(FailureReason::ConnectionBreak, "connection broke");
    let expected_lost_text = reset_failed_notice(&lost_err);
    let expected_lost_reason = reset_failed_reason(&lost_err);
    let (model, lost_actions) = model.apply(
        reply_event(send_reset_id(retry_actions), Err(lost_err)),
        &mut ids,
    );
    assert_eq!(model.dialog_state(), ResetDialogState::Open);
    assert_eq!(
        lost_actions,
        vec![
            error_notice(expected_lost_text, expected_lost_reason),
            SettingsResetAction::SetDialogBusy(false)
        ]
    );

    let clear = SettingsResetEvent::EnvironmentLive { problem: None };
    let (model, reconnect_actions) = model.apply(clear, &mut ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert!(!model.notice_visible());
    assert_eq!(reconnect_actions.len(), 2);
}

#[test]
fn b72_b187_e26_stale_reply_and_id_generation_failure_attach_reason_and_unlatch_dialog() {
    let model = model_with_open_dialog(SETTINGS_REJECTED_NOTICE_TEXT);
    let mut bad_ids = failing_id_source(IdError::RandomSourceFailed);
    let (model, id_actions) = model.apply(SettingsResetEvent::DialogConfirmed, &mut bad_ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Open);
    assert_eq!(model.in_flight_command_id(), None);
    let id_reason = IdError::RandomSourceFailed.message();
    assert_eq!(
        id_actions,
        vec![
            SettingsResetAction::ShowStatusNotice {
                id: SETTINGS_RESET_ID_FAILED_NOTICE_ID,
                kind: NoticeKind::Error,
                text: id_failure_notice(id_reason),
                reason: Some(id_reason.to_string()),
            },
            SettingsResetAction::SetDialogBusy(false),
        ]
    );

    let mut good_ids = fixed_id_source();
    let (model, _) = model.apply(SettingsResetEvent::DialogConfirmed, &mut good_ids);
    let stale = reply_event(STALE_COMMAND_ID.to_string(), Ok(()));
    let (model, stale_actions) = model.apply(stale, &mut good_ids);
    assert!(stale_actions.is_empty());
    assert_eq!(model.dialog_state(), ResetDialogState::Resetting);

    let clear = SettingsResetEvent::EnvironmentLive { problem: None };
    let (model, _) = model.apply(clear, &mut good_ids);
    let fail = refusal_error(ErrorTag::Unavailable, None, SECRET_MARKER);
    let expected = reset_failed_notice(&fail);
    let expected_reason = reset_failed_reason(&fail);
    let reply = reply_event(FIXED_COMMAND_ID.to_string(), Err(fail));
    let (model, clear_fail) = model.apply(reply, &mut good_ids);
    assert_eq!(model.dialog_state(), ResetDialogState::Closed);
    assert_eq!(
        clear_fail,
        vec![
            error_notice(expected, expected_reason),
            SettingsResetAction::CloseDialog
        ]
    );
}

#[test]
fn b185_b186_narrow_short_viewport_bounds_stay_inside_window() {
    let (wide_w, wide_h) = dialog_box_bounds(1280.0, 800.0, 480.0, 24.0);
    assert_near(wide_w, 480.0);
    assert_near(wide_h, 752.0);

    let (narrow_w, short_h) = dialog_box_bounds(320.0, 240.0, 480.0, 16.0);
    assert_near(narrow_w, 288.0);
    assert_near(short_h, 208.0);

    let (tiny_w, tiny_h) = dialog_box_bounds(20.0, 10.0, 480.0, 16.0);
    assert_near(tiny_w, 0.0);
    assert_near(tiny_h, 0.0);

    let (notice_w, notice_h) = notice_box_bounds(320.0, 240.0, 400.0, 48.0, 16.0, 12.0);
    assert_near(notice_w, 288.0);
    assert_near(notice_h, 180.0);

    let (notice_tiny_w, notice_tiny_h) = notice_box_bounds(10.0, 40.0, 400.0, 48.0, 16.0, 12.0);
    assert_near(notice_tiny_w, 0.0);
    assert_near(notice_tiny_h, 0.0);
}

#[test]
fn a43_b159_binding_problem_notice_shows_first_message_once_and_skips_reconnect() {
    let first = "Rule 1 for new_thread has an unreadable chord.".to_string();
    let second = "Rule 2 for stop_work has an unreadable condition.".to_string();

    let (model, shown) = BindingProblemNoticeModel::new().apply_live_problems(Some(first.clone()));
    assert_eq!(shown.as_deref(), Some(first.as_str()));

    let (model, reconnect) = model.apply_live_problems(Some(first.clone()));
    assert_eq!(reconnect, None);

    let (model, changed) = model.apply_live_problems(Some(second.clone()));
    assert_eq!(changed.as_deref(), Some(second.as_str()));

    let (model, cleared) = model.apply_live_problems(None);
    assert_eq!(cleared, None);

    let (_model, shown_again) = model.apply_live_problems(Some(first.clone()));
    assert_eq!(shown_again.as_deref(), Some(first.as_str()));
}
