//! Table tests covering every error-notice producer that carries a copyable reason.
//! Deleting any `.with_reason(...)` call in these producers makes these tests fail.

use raktar_client::ClientError;

use crate::add_step::draft_open_failed_notice;
use crate::add_step_model::{AddStepRefusal, create_error_notice, local_refusal_notice};
use crate::approval_decline::DeclineNotice;
use crate::approval_decline_host::decline_error_notice;
use crate::chooser_host::{agent_check_failed_notice, mode_failure_notice, mode_uncertain_notice};
use crate::client_ids::IdError;
use crate::composer_send::{composer_notice_from_spec, send_id_failed_notice};
use crate::first_send_host::first_send_error_notice;
use crate::local_state::ThreadTextKey;
use crate::new_thread::new_thread_failed_notice;
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::queue_edit_model::{QueueEditAction, QueueEditModel, QueueRemoveOutcome};
use crate::queue_model::QueuedMessageRow;
use crate::queue_notice_host::queue_timed_notice;
use crate::send_machine::{ComposerNoticeSpec, CopyOffer, NoticeCause};
use crate::settings_reset_host::status_notice;
use crate::settings_reset_model::{SettingsResetAction, SettingsResetEvent, SettingsResetModel};
use crate::settings_reset_texts::{SETTINGS_REJECTED_NOTICE_TEXT, reset_failed_reason};
use crate::stop_host::{stop_failure_notice, stop_notice_to_notice};
use crate::stop_model::StopNotice;
use crate::thread_delete_host::delete_error_notice;
use crate::thread_rename_host::rename_error_notice;
use crate::url_opener::url_open_failed_notice;
use raktar_wire::{ErrorPayload, ErrorTag};

fn assert_reason_table(cases: &[(&str, Notice, Option<&str>)]) {
    for (name, notice, expected) in cases {
        assert_eq!(notice.copy_reason(), *expected, "producer {name}");
    }
}

#[test]
fn b72_dialog_and_approval_producers_attach_reason() {
    let refusal = local_refusal_notice(&AddStepRefusal::DialogFailed);
    assert!(refusal.copy_reason().is_some());
    assert_reason_table(&[
        (
            "add_step::draft_open_failed_notice",
            draft_open_failed_notice("disk full".to_string()),
            Some("disk full"),
        ),
        (
            "add_step_model::create_error_notice",
            create_error_notice(&ClientError::runtime("bad root")),
            Some("the connection client is not running"),
        ),
        (
            "approval_decline::answer_failed",
            decline_error_notice(DeclineNotice::AnswerFailed {
                reason: "stale approval".to_string(),
            }),
            Some("stale approval"),
        ),
        (
            "approval_decline::connection_lost",
            decline_error_notice(DeclineNotice::ConnectionLost {
                reason: "socket closed".to_string(),
            }),
            Some("socket closed"),
        ),
        (
            "approval_decline::request_ended_no_reason",
            decline_error_notice(DeclineNotice::RequestEnded),
            None,
        ),
    ]);
}

#[test]
fn b72_chooser_new_thread_and_stop_producers_attach_reason() {
    assert_reason_table(&[
        (
            "chooser_host::mode_failure",
            mode_failure_notice("mode refused"),
            Some("mode refused"),
        ),
        (
            "chooser_host::mode_uncertain",
            mode_uncertain_notice("link dropped"),
            Some("link dropped"),
        ),
        (
            "chooser_host::agent_check_failed",
            agent_check_failed_notice("missing binary"),
            Some("missing binary"),
        ),
        (
            "new_thread::new_thread_failed_notice",
            new_thread_failed_notice("state write error"),
            Some("state write error"),
        ),
        (
            "stop_host::stop_failure_notice",
            stop_failure_notice("id generation failed"),
            Some("id generation failed"),
        ),
        (
            "stop_host::stop_notice_with_reason",
            stop_notice_to_notice(StopNotice {
                id: "stop-failed",
                kind: NoticeKind::Error,
                text: "Stop failed: refused".to_string(),
                reason: Some("refused".to_string()),
            }),
            Some("refused"),
        ),
    ]);
}

#[test]
fn b72_composer_and_first_send_producers_attach_reason() {
    let filled = ComposerNoticeSpec {
        id: "s2".to_string(),
        kind: NoticeKind::Error,
        cause: NoticeCause::SendRefused {
            reason: "rate limit".to_string(),
        },
        copy: Some(CopyOffer {
            key: ThreadTextKey::new("env", "t1"),
            message_id: "m1".to_string(),
            text: "unsent message".to_string(),
        }),
        end: NoticeEnd::UntilRemoved,
    };
    let empty = ComposerNoticeSpec {
        copy: None,
        end: NoticeEnd::AfterFiveSeconds,
        ..filled.clone()
    };
    let quota = NoticeCause::SendRefused {
        reason: "quota exceeded".to_string(),
    };
    assert_reason_table(&[
        ("send_id", send_id_failed_notice("entropy"), Some("entropy")),
        (
            "empty",
            composer_notice_from_spec(&empty),
            Some("rate limit"),
        ),
        ("filled_b25", composer_notice_from_spec(&filled), None),
        (
            "first_empty",
            first_send_error_notice("m2", "hi", true, quota.clone()),
            Some("quota exceeded"),
        ),
        (
            "first_filled",
            first_send_error_notice("m3", "hi", false, quota),
            None,
        ),
    ]);
}

fn timed_notice_from_actions(actions: Vec<QueueEditAction>) -> Notice {
    actions
        .into_iter()
        .find_map(|action| match action {
            QueueEditAction::PushTimedNotice {
                id,
                kind,
                text,
                reason,
            } => Some(queue_timed_notice(id, kind, text, reason)),
            _ => None,
        })
        .expect("expected timed notice action")
}

#[test]
fn b72_queue_timed_error_producers_attach_reason() {
    let key = ThreadTextKey::new("env", "t1");
    let row = QueuedMessageRow {
        run_id: "r1".to_string(),
        ordinal: 1,
        message_id: "m1".to_string(),
        maker: "user".to_string(),
        text: "hello".to_string(),
        created_at: None,
        on_hold: false,
    };
    let mut model = QueueEditModel::new();
    let _ = model.start_edit(key.clone(), &row);
    let edit_id_err =
        timed_notice_from_actions(model.submit_edit(true, true, || Err("rng down".to_string())));
    let _ = model.cancel_edit();
    let rm_id_err = timed_notice_from_actions(model.request_remove(
        &key,
        "r1",
        std::slice::from_ref(&row),
        false,
        true,
        || Err("rng busy".to_string()),
    ));
    let _ = model.request_remove(&key, "r1", std::slice::from_ref(&row), false, true, || {
        Ok("cmd-1".to_string())
    });
    let rm_refused = timed_notice_from_actions(model.on_remove_reply(
        "cmd-1",
        QueueRemoveOutcome::Refused {
            reason: "locked".to_string(),
        },
    ));
    assert_reason_table(&[
        ("queue_edit_id_err", edit_id_err, Some("rng down")),
        ("queue_remove_id_err", rm_id_err, Some("rng busy")),
        ("queue_remove_refused", rm_refused, Some("locked")),
    ]);
}

fn reset_status_notice(actions: Vec<SettingsResetAction>) -> Notice {
    actions
        .into_iter()
        .find_map(|action| match action {
            SettingsResetAction::ShowStatusNotice {
                id,
                kind,
                text,
                reason,
            } => Some(status_notice(id, kind, text, reason)),
            _ => None,
        })
        .expect("expected status notice action")
}

fn reset_command_id(actions: Vec<SettingsResetAction>) -> String {
    actions
        .into_iter()
        .find_map(|action| match action {
            SettingsResetAction::SendReset { command_id } => Some(command_id),
            _ => None,
        })
        .expect("expected send reset command")
}

#[test]
fn b72_e26_settings_reset_producers_attach_safe_reason() {
    let mut ok_ids = || Ok("reset1".to_string());
    let mut bad_ids = || Err(IdError::RandomSourceFailed);
    let (model, _) = SettingsResetModel::new().apply(
        SettingsResetEvent::EnvironmentLive {
            problem: Some(SETTINGS_REJECTED_NOTICE_TEXT.to_string()),
        },
        &mut ok_ids,
    );
    let (open, _) = model.apply(SettingsResetEvent::ResetRequested, &mut ok_ids);
    let (open, id_actions) = open.apply(SettingsResetEvent::DialogConfirmed, &mut bad_ids);
    let id_notice = reset_status_notice(id_actions);

    let (resetting, send_actions) = open.apply(SettingsResetEvent::DialogConfirmed, &mut ok_ids);
    let server_err = ClientError::server(ErrorPayload::new(
        ErrorTag::InternalError,
        "raw-secret-text",
    ));
    let expected_reason = reset_failed_reason(&server_err);
    let (open_again, fail_actions) = resetting.apply(
        SettingsResetEvent::ResetReply {
            command_id: reset_command_id(send_actions),
            result: Err(server_err),
        },
        &mut ok_ids,
    );
    let fail_notice = reset_status_notice(fail_actions);
    let (resetting, retry_actions) =
        open_again.apply(SettingsResetEvent::DialogConfirmed, &mut ok_ids);
    let (_, ok_actions) = resetting.apply(
        SettingsResetEvent::ResetReply {
            command_id: reset_command_id(retry_actions),
            result: Ok(()),
        },
        &mut ok_ids,
    );
    assert_reason_table(&[
        (
            "settings_reset::id_failed",
            id_notice,
            Some(IdError::RandomSourceFailed.message()),
        ),
        (
            "settings_reset::reset_failed",
            fail_notice,
            Some(expected_reason),
        ),
        (
            "settings_reset::reset_ok",
            reset_status_notice(ok_actions),
            None,
        ),
    ]);
}

#[test]
fn b72_rename_and_delete_error_producers_attach_reason() {
    assert_reason_table(&[
        (
            "thread_rename_host::rename_error_notice",
            rename_error_notice(
                "rename-failed:t1".to_string(),
                "Could not rename the thread: server busy".to_string(),
                "server busy".to_string(),
            ),
            Some("server busy"),
        ),
        (
            "thread_delete_host::delete_error_notice",
            delete_error_notice(
                "delete-failed:t1".to_string(),
                "Could not delete the thread: permission denied".to_string(),
                "permission denied".to_string(),
            ),
            Some("permission denied"),
        ),
        (
            "url_opener::url_open_failed_notice",
            url_open_failed_notice("could not start the system browser: NotFound"),
            Some("could not start the system browser: NotFound"),
        ),
    ]);
}
