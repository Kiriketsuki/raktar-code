#![allow(dead_code)]

use super::*;

fn sample_request(message: &str, command: &str) -> ThreadSendRequest {
    ThreadSendRequest {
        key: ThreadTextKey::new("env", "thread"),
        text: " hello ".to_string(),
        delivery: MessageDelivery::Automatic,
        message_id: message.to_string(),
        command_id: command.to_string(),
    }
}

fn wrap(request: &ThreadSendRequest) -> SendRequest {
    SendRequest::Thread(request.clone())
}

fn saved_machine() -> (SendMachine, ThreadSendRequest) {
    let mut machine = SendMachine::new();
    let request = sample_request("m1", "c1");
    machine.on_event(SendEvent::Requested(wrap(&request)));
    machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Ok(()),
        composer_empty: true,
    });
    (machine, request)
}

#[test]
fn b167_save_comes_before_send_and_early_row_and_second_press_waits() {
    let mut machine = SendMachine::new();
    let request = sample_request("m1", "c1");
    let first = machine.on_event(SendEvent::Requested(wrap(&request)));
    assert_eq!(
        first,
        vec![SendAction::SaveBeforeSend {
            message_id: "m1".to_string(),
            save: SendSave::Thread {
                key: request.key.clone(),
                message_id: "m1".to_string(),
                text: " hello ".to_string(),
            },
        }]
    );
    assert_eq!(machine.state(), &SendState::Saving(wrap(&request)));
    assert!(
        machine
            .on_event(SendEvent::Requested(wrap(&sample_request("m2", "c2"))))
            .is_empty()
    );
    let next = machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Ok(()),
        composer_empty: true,
    });
    assert_eq!(next.len(), 2);
    assert!(matches!(
        next.first(),
        Some(SendAction::SendMessage { command_id, .. }) if command_id == "c1"
    ));
    assert!(matches!(
        next.get(1),
        Some(SendAction::ShowEarlyRow { message_id, .. }) if message_id == "m1"
    ));
    assert_eq!(machine.state(), &SendState::Sent(wrap(&request)));
    assert!(
        machine
            .on_event(SendEvent::Requested(wrap(&sample_request("m2", "c2"))))
            .is_empty()
    );
}

#[test]
fn save_failure_sends_nothing_keeps_text_and_pushes_reason_notice() {
    let mut machine = SendMachine::new();
    let request = sample_request("m1", "c1");
    machine.on_event(SendEvent::Requested(wrap(&request)));
    let actions = machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Err("saved state could not be written".to_string()),
        composer_empty: true,
    });
    assert_eq!(
        actions,
        vec![
            SendAction::ClearEarlyRow {
                key: request.key.clone(),
            },
            SendAction::PutTextBack {
                key: request.key.clone(),
                message_id: "m1".to_string(),
                text: " hello ".to_string(),
            },
            SendAction::PushNotice(ComposerNoticeSpec {
                id: "send-failed-m1".to_string(),
                kind: NoticeKind::Error,
                cause: NoticeCause::SaveFailed {
                    reason: "saved state could not be written".to_string(),
                },
                copy: None,
                end: NoticeEnd::AfterFiveSeconds,
            }),
        ]
    );
    assert_eq!(machine.state(), &SendState::Idle);
    assert!(!actions.iter().any(|action| matches!(
        action,
        SendAction::SendMessage { .. } | SendAction::ShowEarlyRow { .. }
    )));
}

#[test]
fn save_failure_with_filled_composer_offers_copy() {
    let mut machine = SendMachine::new();
    let request = sample_request("m1", "c1");
    machine.on_event(SendEvent::Requested(wrap(&request)));
    let actions = machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Err("saved state could not be written".to_string()),
        composer_empty: false,
    });
    assert!(matches!(
        actions.as_slice(),
        [
            SendAction::ClearEarlyRow { .. },
            SendAction::PushNotice(ComposerNoticeSpec {
                cause: NoticeCause::SaveFailed { .. },
                copy: Some(CopyOffer { .. }),
                end: NoticeEnd::UntilRemoved,
                ..
            })
        ]
    ));
}

#[test]
fn accepted_keeps_early_row_and_clears_saved_copy_and_new_press_gets_new_ids() {
    let (mut machine, request) = saved_machine();
    let actions = machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::Accepted,
        composer_empty: true,
    });
    assert_eq!(
        actions,
        vec![SendAction::ClearSavedCopy {
            key: request.key.clone(),
            message_id: "m1".to_string(),
        }]
    );
    assert_eq!(
        machine.state(),
        &SendState::Ended {
            end: SendEnd::Accepted,
            request: wrap(&request),
        }
    );
    let next = machine.on_event(SendEvent::Requested(wrap(&sample_request("m2", "c2"))));
    assert!(matches!(
        next.as_slice(),
        [SendAction::SaveBeforeSend { message_id, .. }] if message_id == "m2"
    ));
}

#[test]
fn refused_with_empty_composer_puts_text_back() {
    let (mut empty, request) = saved_machine();
    let actions = empty.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::Refused {
            reason: "conflict".to_string(),
        },
        composer_empty: true,
    });
    assert_eq!(
        actions,
        vec![
            SendAction::ClearEarlyRow {
                key: request.key.clone(),
            },
            SendAction::PutTextBack {
                key: request.key.clone(),
                message_id: "m1".to_string(),
                text: " hello ".to_string(),
            },
            SendAction::PushNotice(ComposerNoticeSpec {
                id: "send-failed-m1".to_string(),
                kind: NoticeKind::Error,
                cause: NoticeCause::SendRefused {
                    reason: "conflict".to_string(),
                },
                copy: None,
                end: NoticeEnd::AfterFiveSeconds,
            }),
        ]
    );
}

#[test]
fn not_confirmed_with_filled_composer_offers_copy() {
    let (mut filled, request) = saved_machine();
    let actions = filled.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::NotConfirmed,
        composer_empty: false,
    });
    assert_eq!(
        actions,
        vec![
            SendAction::ClearEarlyRow {
                key: request.key.clone(),
            },
            SendAction::PushNotice(ComposerNoticeSpec {
                id: "send-copy-m1".to_string(),
                kind: NoticeKind::Error,
                cause: NoticeCause::NotConfirmed,
                copy: Some(CopyOffer {
                    key: request.key.clone(),
                    message_id: "m1".to_string(),
                    text: " hello ".to_string(),
                }),
                end: NoticeEnd::UntilRemoved,
            }),
        ]
    );
    assert_eq!(
        filled.state(),
        &SendState::Ended {
            end: SendEnd::NotConfirmed,
            request: wrap(&request),
        }
    );
}

#[test]
fn timeout_restores_text_and_late_message_clears_saved_copy_without_screen_change() {
    let (mut machine, request) = saved_machine();
    let actions = machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::NotConfirmed,
        composer_empty: true,
    });
    assert!(matches!(
        actions.as_slice(),
        [
            SendAction::ClearEarlyRow { .. },
            SendAction::PutTextBack { .. },
            SendAction::PushNotice(ComposerNoticeSpec {
                cause: NoticeCause::NotConfirmed,
                ..
            })
        ]
    ));
    let late = machine.on_event(SendEvent::MessageSeen {
        message_id: "m1".to_string(),
    });
    assert_eq!(
        late,
        vec![SendAction::ClearSavedCopy {
            key: request.key.clone(),
            message_id: "m1".to_string(),
        }]
    );
    assert!(
        machine
            .on_event(SendEvent::MessageSeen {
                message_id: "m1".to_string()
            })
            .is_empty()
    );
}

#[test]
fn connection_lost_ends_with_failure_and_late_reply_changes_nothing_but_clears_copy() {
    let (mut machine, request) = saved_machine();
    machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::ConnectionLost {
            reason: "connection break".to_string(),
        },
        composer_empty: false,
    });
    assert_eq!(
        machine.state(),
        &SendState::Ended {
            end: SendEnd::ConnectionLost,
            request: wrap(&request),
        }
    );
    let late = machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::Accepted,
        composer_empty: false,
    });
    assert_eq!(
        late,
        vec![SendAction::ClearSavedCopy {
            key: request.key,
            message_id: "m1".to_string(),
        }]
    );
}

fn sample_draft(message: &str, command: &str) -> DraftSendRequest {
    DraftSendRequest {
        draft_id: "draft-1".to_string(),
        key: ThreadTextKey::new("env", "thread-new"),
        project_id: "project-1".to_string(),
        title: "first".to_string(),
        provider_id: "local".to_string(),
        model: "model-1".to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        text: " hello ".to_string(),
        message_id: message.to_string(),
        command_id: command.to_string(),
        retries_left: FIRST_SEND_RETRY_LIMIT,
    }
}

#[test]
fn f2_send_request_debug_shows_only_text_and_title_lengths() {
    let request = sample_request("m1", "c1");
    let debug = format!("{request:?}");
    assert!(!debug.contains("hello"));
    assert!(debug.contains("text_len: 7"));
    let draft = sample_draft("m1", "c1");
    let debug = format!("{draft:?}");
    assert!(!debug.contains("first"));
    assert!(!debug.contains("hello"));
    assert!(debug.contains("title_len: 5"));
    assert!(debug.contains("text_len: 7"));
}

#[test]
fn b28_b31_b32_first_send_saves_creates_and_keeps_draft_until_message() {
    let mut machine = SendMachine::new();
    let draft = sample_draft("m1", "c1");
    let requested = machine.on_event(SendEvent::Requested(SendRequest::Draft(draft.clone())));
    assert_eq!(
        requested,
        vec![SendAction::SaveBeforeSend {
            message_id: "m1".to_string(),
            save: SendSave::Draft {
                draft_id: "draft-1".to_string(),
                target: PromotionTarget {
                    environment_id: "env".to_string(),
                    thread_id: "thread-new".to_string(),
                },
                message_id: "m1".to_string(),
            },
        }]
    );
    let started = machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Ok(()),
        composer_empty: false,
    });
    assert!(matches!(
        started.first(),
        Some(SendAction::CreateThread { command_id, .. }) if command_id == "c1"
    ));
    assert!(matches!(
        started.get(1),
        Some(SendAction::ShowEarlyRow { message_id, .. }) if message_id == "m1"
    ));
    let accepted = machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::Accepted,
        composer_empty: false,
    });
    assert_eq!(accepted.len(), 1);
    assert!(matches!(
        accepted.first(),
        Some(SendAction::FirstSendAccepted { draft_id, .. }) if draft_id == "draft-1"
    ));
    assert!(matches!(
        machine.state(),
        SendState::Ended {
            end: SendEnd::Accepted,
            ..
        }
    ));
}

#[test]
fn b32_b62_e19_first_send_repeats_same_id_twice_then_fails() {
    let mut machine = SendMachine::new();
    let draft = sample_draft("m1", "c1");
    machine.on_event(SendEvent::Requested(SendRequest::Draft(draft)));
    machine.on_event(SendEvent::SaveFinished {
        message_id: "m1".to_string(),
        outcome: Ok(()),
        composer_empty: true,
    });
    let reason = "connection break".to_string();
    for retries_left in [1_u8, 0_u8] {
        let actions = machine.on_event(SendEvent::CommandFinished {
            command_id: "c1".to_string(),
            outcome: SendOutcome::ConnectionLost {
                reason: reason.clone(),
            },
            composer_empty: true,
        });
        assert_eq!(
            actions,
            vec![SendAction::FirstSendRetry {
                request: DraftSendRequest {
                    retries_left,
                    ..sample_draft("m1", "c1")
                },
            }]
        );
        assert!(matches!(machine.state(), SendState::Sent(_)));
    }
    let failed = machine.on_event(SendEvent::CommandFinished {
        command_id: "c1".to_string(),
        outcome: SendOutcome::ConnectionLost { reason },
        composer_empty: true,
    });
    assert!(matches!(
        failed.as_slice(),
        [
            SendAction::ClearEarlyRow { .. },
            SendAction::FirstSendFailed {
                composer_empty: true,
                cause: NoticeCause::ConnectionLost { .. },
                ..
            }
        ]
    ));
}
