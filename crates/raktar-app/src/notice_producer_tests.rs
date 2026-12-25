//! Table tests covering every error-notice producer that carries a copyable reason.
//! Deleting any `.with_reason(...)` call in these producers makes these tests fail.

use raktar_client::ClientError;

use crate::add_step::draft_open_failed_notice;
use crate::add_step_model::{AddStepRefusal, create_error_notice, local_refusal_notice};
use crate::approval_decline::DeclineNotice;
use crate::approval_decline_host::decline_error_notice;
use crate::chooser_host::{agent_check_failed_notice, mode_failure_notice, mode_uncertain_notice};
use crate::composer_send::{composer_notice_from_spec, send_id_failed_notice};
use crate::first_send_host::first_send_error_notice;
use crate::local_state::ThreadTextKey;
use crate::new_thread::new_thread_failed_notice;
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::send_machine::{ComposerNoticeSpec, CopyOffer, NoticeCause};
use crate::stop_host::{stop_failure_notice, stop_notice_to_notice};
use crate::stop_model::StopNotice;

fn assert_reason_table(cases: &[(&str, Notice, Option<&str>)]) {
    for (name, notice, expected) in cases {
        assert_eq!(notice.copy_reason(), *expected, "producer {name}");
    }
}

#[test]
fn b72_dialog_approval_chooser_and_new_thread_producers_attach_reason() {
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
    ]);
}

#[test]
fn b72_composer_first_send_and_stop_producers_attach_reason() {
    let filled_spec = ComposerNoticeSpec {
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
    let empty_spec = ComposerNoticeSpec {
        copy: None,
        end: NoticeEnd::AfterFiveSeconds,
        ..filled_spec.clone()
    };
    assert_reason_table(&[
        (
            "composer_send::send_id_failed",
            send_id_failed_notice("entropy failed"),
            Some("entropy failed"),
        ),
        (
            "composer_send::empty_composer_refused",
            composer_notice_from_spec(&empty_spec),
            Some("rate limit"),
        ),
        (
            "composer_send::filled_composer_b25_no_reason_copy",
            composer_notice_from_spec(&filled_spec),
            None,
        ),
        (
            "first_send_host::empty_composer_refused",
            first_send_error_notice(
                "m2",
                "hello",
                true,
                NoticeCause::SendRefused {
                    reason: "quota exceeded".to_string(),
                },
            ),
            Some("quota exceeded"),
        ),
        (
            "first_send_host::filled_composer_b25_no_second_copy",
            first_send_error_notice(
                "m3",
                "hello",
                false,
                NoticeCause::SendRefused {
                    reason: "quota exceeded".to_string(),
                },
            ),
            None,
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
