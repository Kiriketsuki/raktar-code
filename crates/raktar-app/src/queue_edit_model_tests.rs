use raktar_client::{ClientError, FailureReason};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Map, json};

use super::*;
use crate::composer_model::{TEXT_LIMIT_UTF16, TextCheck};
use crate::local_state::ThreadTextKey;
use crate::queue_model::{QueuedMessageRow, RemoveFocusPlan};
use crate::queue_texts;

const ENV_ID: &str = "env-1";
const THREAD_ID: &str = "thread-1";
const OTHER_THREAD_ID: &str = "thread-2";
const SECRET_USER_TEXT: &str = "secret-user-composer-text-99";
const SECRET_QUEUE_TEXT: &str = "secret-queued-message-text-88";

fn thread_key() -> ThreadTextKey {
    ThreadTextKey::new(ENV_ID, THREAD_ID)
}

fn other_thread_key() -> ThreadTextKey {
    ThreadTextKey::new(ENV_ID, OTHER_THREAD_ID)
}

fn row(run_id: &str, text: &str, on_hold: bool) -> QueuedMessageRow {
    QueuedMessageRow {
        run_id: run_id.to_string(),
        ordinal: 1,
        message_id: format!("msg-{run_id}"),
        maker: "user".to_string(),
        text: text.to_string(),
        created_at: None,
        on_hold,
    }
}

fn next_id(counter: &mut usize) -> Result<String, String> {
    *counter += 1;
    Ok(format!("cmd-{counter}"))
}

#[test]
fn b50_table_covers_all_four_cases() {
    assert_eq!(
        resolve_b50(true, "old", "changed", "prior"),
        B50Outcome::UpdateSucceeded
    );
    assert_eq!(
        resolve_b50(false, "old", "old", "prior"),
        B50Outcome::TextUnchanged
    );
    assert_eq!(
        resolve_b50(false, "old", "changed", ""),
        B50Outcome::MovedToComposer
    );
    assert_eq!(
        resolve_b50(false, "old", "changed", "   "),
        B50Outcome::MovedToComposer
    );
    assert_eq!(
        resolve_b50(false, "old", "changed", "prior"),
        B50Outcome::Dropped
    );
    assert_eq!(resolve_b50(false, "old", "   ", ""), B50Outcome::Dropped);
}

#[test]
fn b48_b49_edit_keeps_earlier_text_and_restores_on_cancel_and_update() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "First queued", false);
    let mut id = 0;

    // Start edit: puts queued text in composer without saving it as unsent text.
    let actions = model.start_edit(key.clone(), &first);
    assert_eq!(
        actions,
        vec![QueueEditAction::SetComposerText {
            key: key.clone(),
            text: "First queued".to_string(),
            persist_unsent: false,
            focus: true,
        }]
    );
    assert_eq!(model.editing_run_id(&key), Some("r1"));

    // Cancel restores the live saved unsent text without holding a stale copy.
    model.on_text_changed("Discarded edit");
    let cancel_actions = model.cancel_edit();
    assert_eq!(
        cancel_actions,
        vec![QueueEditAction::RestoreSavedUnsent {
            key: key.clone(),
            focus: true,
        }]
    );
    assert!(!model.is_editing());

    // Edit again and submit update.
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("  Updated text  ");
    let submit = model.submit_edit(true, true, || next_id(&mut id));
    assert_eq!(
        submit,
        vec![QueueEditAction::SendEdit {
            command_id: "cmd-1".to_string(),
            attempt_id: 1,
            thread_id: THREAD_ID.to_string(),
            run_id: "r1".to_string(),
            text: "Updated text".to_string(),
        }]
    );
    assert!(model.is_updating());

    // Two fast presses send only one command.
    assert!(
        model
            .submit_edit(true, true, || next_id(&mut id))
            .is_empty()
    );

    // Reply accepted restores the earlier composer text with no notice.
    let done = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Unsent draft");
    assert_eq!(
        done,
        vec![QueueEditAction::RestoreSavedUnsent { key, focus: true }]
    );
    assert!(!model.is_editing());
}

#[test]
fn b30_b49_blank_and_over_limit_text_block_submit() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Queued", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("   \n\t ");
    assert!(
        model
            .submit_edit(true, true, || next_id(&mut id))
            .is_empty()
    );
    let blank_button = model
        .composer_button(&key, TextCheck::Empty, true, true)
        .expect("edit button");
    assert!(!blank_button.enabled);

    let too_long = "a".repeat(TEXT_LIMIT_UTF16 + 3);
    model.on_text_changed(&too_long);
    assert!(
        model
            .submit_edit(true, true, || next_id(&mut id))
            .is_empty()
    );
    let long_button = model
        .composer_button(&key, TextCheck::TooLong { excess: 3 }, true, true)
        .expect("edit button");
    assert!(!long_button.enabled);
    assert!(
        long_button
            .disabled_reason
            .as_deref()
            .is_some_and(|text| text.contains("3 characters over"))
    );
}

#[test]
fn b50_in_flight_update_waits_for_reply_when_message_leaves_queue() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    // Case 1: Leaves queue while updating, then server says Accepted -> B49 restores prior, no notice.
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Changed");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    assert!(model.on_queue_updated(&key, &[], "Earlier").is_empty());
    assert!(model.is_updating());
    let accepted = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Earlier");
    assert_eq!(
        accepted,
        vec![QueueEditAction::RestoreSavedUnsent {
            key: key.clone(),
            focus: true,
        }]
    );

    // Case 2: Leaves queue while updating, then server refuses -> B50 drops changed text with notice.
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Changed again");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    assert!(model.on_queue_updated(&key, &[], "Earlier").is_empty());
    let refused = model.on_edit_reply(
        "cmd-2",
        2,
        QueueEditOutcome::Refused {
            reason: "run not queued".to_string(),
            left_queue: false,
        },
        "Earlier",
    );
    assert_eq!(refused.len(), 2);
    assert_eq!(
        refused[0],
        QueueEditAction::RestoreSavedUnsent {
            key: key.clone(),
            focus: true,
        }
    );
    assert_eq!(
        refused[1],
        QueueEditAction::PushTimedNotice {
            id: queue_texts::B50_DROPPED_NOTICE_ID.to_string(),
            kind: NoticeKind::Warning,
            text: queue_texts::B50_DROPPED_NOTICE_TEXT.to_string(),
            reason: None,
        }
    );
    assert!(model.standing_notice(THREAD_ID).is_none());
}

#[test]
fn b50_editing_without_in_flight_update_handles_unchanged_empty_prior_and_filled_prior() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);

    // Text unchanged -> restores prior with no notice.
    let _ = model.start_edit(key.clone(), &first);
    let unchanged = model.on_queue_updated(&key, &[], "Prior");
    assert_eq!(
        unchanged,
        vec![QueueEditAction::RestoreSavedUnsent {
            key: key.clone(),
            focus: true,
        }]
    );

    // Changed with empty composer before -> moves changed text into composer and persists it, with notice.
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Keep this");
    let moved = model.on_queue_updated(&key, &[], "");
    assert_eq!(
        moved,
        vec![
            QueueEditAction::SetComposerText {
                key: key.clone(),
                text: "Keep this".to_string(),
                persist_unsent: true,
                focus: true,
            },
            QueueEditAction::PushTimedNotice {
                id: queue_texts::B50_MOVED_NOTICE_ID.to_string(),
                kind: NoticeKind::Info,
                text: queue_texts::B50_MOVED_NOTICE_TEXT.to_string(),
                reason: None,
            },
        ]
    );

    // Changed with non-empty composer before -> restores prior and drops changed text with notice.
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Will be dropped");
    let dropped = model.on_queue_updated(&key, &[], "Earlier draft");
    assert_eq!(
        dropped,
        vec![
            QueueEditAction::RestoreSavedUnsent { key, focus: true },
            QueueEditAction::PushTimedNotice {
                id: queue_texts::B50_DROPPED_NOTICE_ID.to_string(),
                kind: NoticeKind::Warning,
                text: queue_texts::B50_DROPPED_NOTICE_TEXT.to_string(),
                reason: None,
            },
        ]
    );
}

#[test]
fn e19_refused_update_shows_closable_standing_notice_and_keeps_edit_open() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("New text");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    let refused = model.on_edit_reply(
        "cmd-1",
        1,
        QueueEditOutcome::Refused {
            reason: "bad state".to_string(),
            left_queue: false,
        },
        "Earlier",
    );
    assert!(refused.is_empty());
    assert_eq!(model.editing_run_id(&key), Some("r1"));
    assert!(!model.is_updating());
    let notice = model.standing_notice(THREAD_ID).expect("E19 notice");
    assert!(notice.text.contains("bad state"));
    assert_eq!(notice.reason.as_deref(), Some("bad state"));

    // Closing the notice keeps it away until the next failure.
    model.close_standing_notice();
    assert!(model.standing_notice(THREAD_ID).is_none());
    model.on_text_changed("Newer text");
    assert!(model.standing_notice(THREAD_ID).is_none());

    // Another failure shows it again.
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    let _ = model.on_edit_reply(
        "cmd-2",
        2,
        QueueEditOutcome::Refused {
            reason: "still refused".to_string(),
            left_queue: false,
        },
        "Earlier",
    );
    assert!(
        model
            .standing_notice(THREAD_ID)
            .is_some_and(|n| n.text.contains("still refused"))
    );

    // Message leaving queue ends edit and clears standing notice under B50.
    let left = model.on_queue_updated(&key, &[], "Earlier");
    assert_eq!(left.len(), 2);
    assert!(model.standing_notice(THREAD_ID).is_none());
    assert!(!model.is_editing());
}

#[test]
fn lost_answer_reuses_command_id_for_same_text_and_uses_new_id_for_changed_text() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Same retry text");
    let _ = model.submit_edit(true, true, || next_id(&mut id));

    let lost = model.on_edit_reply(
        "cmd-1",
        1,
        QueueEditOutcome::LostAnswer {
            reason: "connection break".to_string(),
        },
        "Earlier",
    );
    assert!(model.standing_notice(THREAD_ID).is_none());
    assert_eq!(lost.len(), 1);
    assert!(matches!(
        &lost[0],
        QueueEditAction::PushTimedNotice { id, .. } if id == queue_texts::EDIT_LOST_NOTICE_ID
    ));

    // Retry with identical text reuses cmd-1 (repeat-safe) with a new attempt id.
    let retry_same = model.submit_edit(true, true, || next_id(&mut id));
    assert_eq!(
        retry_same,
        vec![QueueEditAction::SendEdit {
            command_id: "cmd-1".to_string(),
            attempt_id: 2,
            thread_id: THREAD_ID.to_string(),
            run_id: "r1".to_string(),
            text: "Same retry text".to_string(),
        }]
    );

    // Lose answer again, then edit text -> must allocate a new command id and attempt id.
    let _ = model.on_connection_changed(false, "Earlier");
    model.on_text_changed("Different text");
    let retry_new = model.submit_edit(true, true, || next_id(&mut id));
    assert_eq!(
        retry_new,
        vec![QueueEditAction::SendEdit {
            command_id: "cmd-2".to_string(),
            attempt_id: 3,
            thread_id: THREAD_ID.to_string(),
            run_id: "r1".to_string(),
            text: "Different text".to_string(),
        }]
    );
}

#[test]
fn b31_b57_e17_remove_sends_once_reports_refusal_and_suppresses_scope_denied() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let queue = vec![row("r1", "One", false), row("r2", "Two", false)];
    let mut id = 0;

    // Offline sends nothing (E17).
    assert!(
        model
            .request_remove(&key, "r1", &queue, false, false, || next_id(&mut id))
            .is_empty()
    );

    // One press sends remove; second fast press sends nothing.
    let sent = model.request_remove(&key, "r1", &queue, true, true, || next_id(&mut id));
    assert_eq!(
        sent,
        vec![QueueEditAction::SendRemove {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ID.to_string(),
            run_id: "r1".to_string(),
        }]
    );
    assert!(model.is_removing("r1"));
    assert!(
        model
            .request_remove(&key, "r1", &queue, true, true, || next_id(&mut id))
            .is_empty()
    );

    // Accepted remove waits for server stream, then moves focus to next row r2.
    assert!(
        model
            .on_remove_reply("cmd-1", QueueRemoveOutcome::Accepted)
            .is_empty()
    );
    let after_stream = model.on_queue_updated(&key, &[row("r2", "Two", false)], "");
    assert_eq!(
        after_stream,
        vec![QueueEditAction::MoveFocusAfterRemove {
            run_id: "r1".to_string(),
            plan: RemoveFocusPlan {
                candidates: vec!["r2".to_string()],
            },
        }]
    );
    assert!(!model.is_removing("r1"));

    // Refused remove notifies person.
    let _ = model.request_remove(&key, "r2", &[row("r2", "Two", false)], false, true, || {
        next_id(&mut id)
    });
    let refused = model.on_remove_reply(
        "cmd-2",
        QueueRemoveOutcome::Refused {
            reason: "server busy".to_string(),
        },
    );
    assert_eq!(refused.len(), 1);
    assert!(matches!(
        &refused[0],
        QueueEditAction::PushTimedNotice {
            id,
            text,
            reason,
            ..
        } if id == queue_texts::REMOVE_FAILED_NOTICE_ID
            && text.contains("server busy")
            && reason.as_deref() == Some("server busy")
    ));
    assert!(!model.is_removing("r2"));

    // B57: scope-denied keeps row in queue with no notice.
    let _ = model.request_remove(&key, "r2", &[row("r2", "Two", false)], false, true, || {
        next_id(&mut id)
    });
    assert!(
        model
            .on_remove_reply("cmd-3", QueueRemoveOutcome::ScopeDenied)
            .is_empty()
    );
    assert!(!model.is_removing("r2"));
}

#[test]
fn b57_missing_operate_scope_disables_save_and_blocks_submit() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    let button = model
        .composer_button(&key, TextCheck::Ok, true, false)
        .expect("edit button");
    assert!(!button.enabled);
    assert_eq!(
        button.disabled_reason.as_deref(),
        Some(composer_texts::SEND_DISABLED_SCOPE)
    );
    assert!(
        model
            .submit_edit(true, false, || next_id(&mut id))
            .is_empty()
    );
}

#[test]
fn lifecycle_events_thread_change_delete_env_change_and_stop_hold() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);

    // Stop puts queued run on hold: edit stays open (B21, E16).
    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Still editing");
    let held_update = model.on_queue_updated(&key, &[row("r1", "Original", true)], "Earlier");
    assert!(held_update.is_empty());
    assert_eq!(model.editing_run_id(&key), Some("r1"));

    // Switching thread closes edit and clears composer bound to the old thread (T2).
    let left = model.on_thread_changed(Some(&other_thread_key()));
    assert_eq!(
        left,
        vec![QueueEditAction::ClearComposer { key: key.clone() }]
    );
    assert!(!model.is_editing());

    // Deleted thread clears edit and composer with no B50 notice (Q4).
    let _ = model.start_edit(key.clone(), &first);
    let deleted = model.on_thread_deleted(&key);
    assert_eq!(
        deleted,
        vec![QueueEditAction::ClearComposer { key: key.clone() }]
    );
    assert!(!model.is_editing());

    // New environment identity clears edit, composer and pending removes (Q4).
    let mut id = 0;
    let _ = model.start_edit(key.clone(), &first);
    let _ = model.request_remove(
        &key,
        "r2",
        &[first, row("r2", "Two", false)],
        false,
        true,
        || next_id(&mut id),
    );
    let env_changed = model.on_environment_identity_changed(ENV_ID);
    assert_eq!(env_changed, vec![QueueEditAction::ClearComposer { key }]);
    assert!(!model.is_editing());
    assert!(!model.is_removing("r2"));
}

#[test]
fn q2_typing_while_updating_keeps_new_text_and_allocates_new_command_id() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("First edit");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    model.on_text_changed("First edit plus more");
    let accepted = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Prior");
    assert!(accepted.is_empty());
    assert_eq!(model.editing_run_id(&key), Some("r1"));
    assert!(!model.is_updating());

    let next_submit = model.submit_edit(true, true, || next_id(&mut id));
    assert_eq!(
        next_submit,
        vec![QueueEditAction::SendEdit {
            command_id: "cmd-2".to_string(),
            attempt_id: 2,
            thread_id: THREAD_ID.to_string(),
            run_id: "r1".to_string(),
            text: "First edit plus more".to_string(),
        }]
    );

    // Typing more and then message leaves queue before Accepted -> B50 runs for new text.
    model.on_text_changed("Even newer text");
    assert!(model.on_queue_updated(&key, &[], "").is_empty());
    let b50 = model.on_edit_reply("cmd-2", 2, QueueEditOutcome::Accepted, "");
    assert_eq!(
        b50,
        vec![
            QueueEditAction::SetComposerText {
                key,
                text: "Even newer text".to_string(),
                persist_unsent: true,
                focus: true,
            },
            QueueEditAction::PushTimedNotice {
                id: queue_texts::B50_MOVED_NOTICE_ID.to_string(),
                kind: NoticeKind::Info,
                text: queue_texts::B50_MOVED_NOTICE_TEXT.to_string(),
                reason: None,
            },
        ]
    );
}

#[test]
fn q10_late_accepted_disconnect_remove_notice_and_left_queue_focus() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let queue = vec![row("r1", "One", false), row("r2", "Two", false)];
    let mut id = 0;

    // Late Accepted after connection loss closes edit cleanly.
    let _ = model.start_edit(key.clone(), &queue[0]);
    model.on_text_changed("Updated");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    let _ = model.on_connection_changed(false, "Prior");
    assert!(model.is_editing());
    let late = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Prior");
    assert_eq!(
        late,
        vec![QueueEditAction::RestoreSavedUnsent {
            key: key.clone(),
            focus: true,
        }]
    );
    assert!(!model.is_editing());

    // Lost connection during in-flight remove notifies the person.
    let _ = model.request_remove(&key, "r1", &queue, true, true, || next_id(&mut id));
    let lost_remove = model.on_connection_changed(false, "");
    assert_eq!(lost_remove.len(), 1);
    assert!(matches!(
        &lost_remove[0],
        QueueEditAction::PushTimedNotice { id, .. } if id == queue_texts::REMOVE_FAILED_NOTICE_ID
    ));
    assert!(!model.is_removing("r1"));

    // LeftQueue reply before stream update preserves keyboard focus target.
    let _ = model.request_remove(&key, "r1", &queue, true, true, || next_id(&mut id));
    assert!(
        model
            .on_remove_reply("cmd-3", QueueRemoveOutcome::LeftQueue)
            .is_empty()
    );
    let moved = model.on_queue_updated(&key, &[row("r2", "Two", false)], "");
    assert_eq!(
        moved,
        vec![QueueEditAction::MoveFocusAfterRemove {
            run_id: "r1".to_string(),
            plan: RemoveFocusPlan {
                candidates: vec!["r2".to_string()],
            },
        }]
    );
}

#[test]
fn t3_cancel_during_update_changes_nothing() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("In flight");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    assert!(model.is_updating());

    assert!(model.cancel_edit().is_empty());
    assert!(model.is_updating());
    assert_eq!(model.editing_run_id(&key), Some("r1"));

    let done = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Prior");
    assert_eq!(
        done,
        vec![QueueEditAction::RestoreSavedUnsent { key, focus: true }]
    );
    assert!(!model.is_editing());
}

#[test]
fn t4_stale_failure_ignores_old_attempt_while_late_accepted_still_closes() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", "Original", false);
    let mut id = 0;

    let _ = model.start_edit(key.clone(), &first);
    model.on_text_changed("Retry me");
    let _ = model.submit_edit(true, true, || next_id(&mut id));
    let _ = model.on_connection_changed(false, "Prior");
    let retry = model.submit_edit(true, true, || next_id(&mut id));
    assert!(matches!(
        retry.as_slice(),
        [QueueEditAction::SendEdit { command_id, attempt_id: 2, .. }] if command_id == "cmd-1"
    ));

    // Stale refusal and stale lost answer for attempt 1 never end attempt 2.
    assert!(
        model
            .on_edit_reply(
                "cmd-1",
                1,
                QueueEditOutcome::Refused {
                    reason: "old failure".to_string(),
                    left_queue: false,
                },
                "Prior",
            )
            .is_empty()
    );
    assert!(model.is_updating());
    assert!(model.standing_notice(THREAD_ID).is_none());
    assert!(
        model
            .on_edit_reply(
                "cmd-1",
                1,
                QueueEditOutcome::LostAnswer {
                    reason: "old lost answer".to_string(),
                },
                "Prior",
            )
            .is_empty()
    );
    assert!(model.is_updating());
    assert!(model.standing_notice(THREAD_ID).is_none());

    // Late Accepted of attempt 1 still counts as accepted for the same command id.
    let done = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::Accepted, "Prior");
    assert_eq!(
        done,
        vec![QueueEditAction::RestoreSavedUnsent { key, focus: true }]
    );
    assert!(!model.is_editing());
}

#[test]
fn error_mapping_distinguishes_refusal_run_not_queued_scope_denied_and_lost() {
    let mut details = Map::new();
    details.insert("reason".to_string(), json!("run-not-queued"));
    let not_queued = ClientError::server(
        ErrorPayload::new(ErrorTag::Conflict, "run is not queued").with_details(details),
    );
    assert_eq!(
        map_edit_reply_error(&not_queued, true),
        QueueEditOutcome::Refused {
            reason: "run is not queued".to_string(),
            left_queue: true,
        }
    );
    assert_eq!(
        map_remove_reply_error(&not_queued, true),
        QueueRemoveOutcome::LeftQueue
    );

    let scope = ClientError::server(ErrorPayload::new(ErrorTag::ScopeDenied, "missing scope"));
    assert_eq!(
        map_remove_reply_error(&scope, true),
        QueueRemoveOutcome::ScopeDenied
    );

    let transport = ClientError::transport(FailureReason::ConnectionBreak, "connection lost");
    assert!(matches!(
        map_edit_reply_error(&transport, true),
        QueueEditOutcome::LostAnswer { .. }
    ));
}

#[test]
fn debug_output_redacts_all_user_and_queued_text() {
    let mut model = QueueEditModel::new();
    let key = thread_key();
    let first = row("r1", SECRET_QUEUE_TEXT, false);
    let actions = model.start_edit(key, &first);
    model.on_text_changed(SECRET_USER_TEXT);
    let model_debug = format!("{model:?}");
    let actions_debug = format!("{actions:?}");
    assert!(!model_debug.contains(SECRET_USER_TEXT));
    assert!(!model_debug.contains(SECRET_QUEUE_TEXT));
    assert!(!actions_debug.contains(SECRET_USER_TEXT));
    assert!(!actions_debug.contains(SECRET_QUEUE_TEXT));
}

#[test]
fn q10_k4_deleted_thread_in_other_environment_keeps_edit_and_remove() {
    let mut model = QueueEditModel::new();
    let env1 = thread_key();
    let env2 = ThreadTextKey::new("env-2", THREAD_ID);
    let rows = [row("r1", "One", false), row("r2", "Two", false)];
    let mut id = 0;
    let _ = model.start_edit(env1.clone(), &rows[0]);
    let _ = model.request_remove(&env1, "r2", &rows, false, true, || next_id(&mut id));
    assert!(model.on_thread_deleted(&env2).is_empty());
    assert!(model.is_editing() && model.is_removing("r2"));
    let cleared = model.on_thread_deleted(&env1);
    assert_eq!(cleared, vec![QueueEditAction::ClearComposer { key: env1 }]);
    assert!(!model.is_editing() && !model.is_removing("r2"));
}
