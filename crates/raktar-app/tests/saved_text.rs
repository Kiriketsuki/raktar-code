use std::collections::{BTreeMap, BTreeSet};

use raktar_app::local_state::{Draft, LocalState, PromotionTarget, ThreadTextKey, put_draft};
use raktar_app::saved_text::{
    LiveDataFacts, SavedTextEffect, accept_send_copy, clear_thread_text, delete_thread_texts,
    dismiss_send_copy, fail_send, record_send_copy, resolve_saved_text_on_start, set_thread_text,
};

const ENVIRONMENT_ID: &str = "env-1";
const OTHER_ENVIRONMENT_ID: &str = "env-2";
const THREAD_ID: &str = "thread-1";
const OTHER_THREAD_ID: &str = "thread-2";
const NEW_THREAD_ID: &str = "thread-new";
const DRAFT_ID: &str = "draft-1";
const MESSAGE_1: &str = "message-1";
const MESSAGE_2: &str = "message-2";
const FIRST_TEXT: &str = "first text";
const SECOND_TEXT: &str = "second text";
const CREATED_AT_MS: i64 = 1_700_000_000_000;

fn key(thread_id: &str) -> ThreadTextKey {
    ThreadTextKey::new(ENVIRONMENT_ID, thread_id)
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn facts_live(
    environment_id: &str,
    held: &[&str],
    deleted: &[&str],
    loaded: &[(&str, &[&str])],
) -> LiveDataFacts {
    let mut facts = LiveDataFacts::live(environment_id)
        .with_held_threads(set(held))
        .with_deleted_threads(set(deleted));
    for (thread_id, message_ids) in loaded {
        facts = facts.with_thread_messages(*thread_id, set(message_ids));
    }
    facts
}

fn promoting_draft_in(environment_id: &str, thread_id: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: environment_id.to_string(),
        project_id: "project-1".to_string(),
        created_at_ms: CREATED_AT_MS,
        text: FIRST_TEXT.to_string(),
        configured_provider: Some("provider-1".to_string()),
        model: Some("model-1".to_string()),
        permission_mode: Some("ask".to_string()),
        promotion_target: Some(PromotionTarget {
            environment_id: environment_id.to_string(),
            thread_id: thread_id.to_string(),
        }),
        first_message_id: Some(MESSAGE_1.to_string()),
    }
}

fn promoting_draft() -> Draft {
    promoting_draft_in(ENVIRONMENT_ID, NEW_THREAD_ID)
}

fn put_effect(thread_id: &str, text: &str) -> SavedTextEffect {
    SavedTextEffect::PutInComposer {
        key: key(thread_id),
        text: text.to_string(),
    }
}

fn notice_effect(thread_id: &str, message_id: &str, text: &str) -> SavedTextEffect {
    SavedTextEffect::OfferInNotice {
        key: key(thread_id),
        message_id: message_id.to_string(),
        text: text.to_string(),
    }
}

#[test]
fn b166_a53_saved_unsent_text_stays_per_thread_and_returns_after_reopen() {
    let state = set_thread_text(LocalState::default(), &key(THREAD_ID), FIRST_TEXT);
    let state = set_thread_text(state, &key(OTHER_THREAD_ID), SECOND_TEXT);
    assert_eq!(
        state.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        state.thread_texts.unsent_text(&key(OTHER_THREAD_ID)),
        Some(SECOND_TEXT)
    );
    let reopened = set_thread_text(state.clone(), &key(THREAD_ID), FIRST_TEXT);
    assert_eq!(reopened, state);
    let cleared = clear_thread_text(reopened, &key(THREAD_ID));
    assert_eq!(cleared.thread_texts.unsent_text(&key(THREAD_ID)), None);
}

#[test]
fn b166_a53_clear_and_discard_delete_only_the_composer_text() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    let state = clear_thread_text(state, &key(THREAD_ID));
    assert_eq!(state.thread_texts.unsent_text(&key(THREAD_ID)), None);
    assert_eq!(
        state.thread_texts.send_copy(&key(THREAD_ID), MESSAGE_1),
        Some(FIRST_TEXT)
    );
}

#[test]
fn b166_b167_delete_thread_removes_its_unsent_text_and_all_copies() {
    let state = set_thread_text(LocalState::default(), &key(OTHER_THREAD_ID), SECOND_TEXT);
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_2, SECOND_TEXT);
    let state = delete_thread_texts(state, &key(THREAD_ID));
    assert!(state.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert_eq!(
        state.thread_texts.unsent_text(&key(OTHER_THREAD_ID)),
        Some(SECOND_TEXT)
    );
}

#[test]
fn b167_send_copy_clears_composer_and_keeps_send_order() {
    let state = set_thread_text(LocalState::default(), &key(THREAD_ID), FIRST_TEXT);
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    assert_eq!(state.thread_texts.unsent_text(&key(THREAD_ID)), None);
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_2, SECOND_TEXT);
    let ids: Vec<Option<&str>> = state
        .thread_texts
        .entries(&key(THREAD_ID))
        .iter()
        .map(|entry| entry.message_id.as_deref())
        .collect();
    assert_eq!(ids, vec![Some(MESSAGE_1), Some(MESSAGE_2)]);
}

#[test]
fn b167_order_reply_arrives_before_or_after_app_end_keeps_one_text() {
    let typed = set_thread_text(LocalState::default(), &key(THREAD_ID), FIRST_TEXT);
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (reloaded_typed, effects) = resolve_saved_text_on_start(typed.clone(), &loaded);
    assert_eq!(
        reloaded_typed.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert!(effects.is_empty());
    let sent = record_send_copy(typed, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    let accepted = accept_send_copy(sent.clone(), &key(THREAD_ID), MESSAGE_1);
    assert!(accepted.thread_texts.entries(&key(THREAD_ID)).is_empty());
    let held = facts_live(
        ENVIRONMENT_ID,
        &[THREAD_ID],
        &[],
        &[(THREAD_ID, &[MESSAGE_1])],
    );
    let (after_reply, effects) = resolve_saved_text_on_start(sent, &held);
    assert!(after_reply.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert!(effects.is_empty());
    let (after_end, effects) = resolve_saved_text_on_start(accepted, &held);
    assert!(after_end.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert!(effects.is_empty());
}

#[test]
fn b167_order_send_fails_with_empty_composer_before_or_after_app_end() {
    let typed = set_thread_text(LocalState::default(), &key(THREAD_ID), FIRST_TEXT);
    let sent = record_send_copy(typed, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (after_fail, effect) = fail_send(sent.clone(), &key(THREAD_ID), MESSAGE_1);
    assert_eq!(
        after_fail.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        after_fail
            .thread_texts
            .send_copy(&key(THREAD_ID), MESSAGE_1),
        None
    );
    assert_eq!(effect, Some(put_effect(THREAD_ID, FIRST_TEXT)));
    let (after_restart, restart_effects) = resolve_saved_text_on_start(after_fail, &loaded);
    assert_eq!(
        after_restart.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert!(restart_effects.is_empty());
    let (before_fail_restart, before_effects) = resolve_saved_text_on_start(sent, &loaded);
    assert_eq!(
        before_fail_restart
            .thread_texts
            .unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        before_fail_restart
            .thread_texts
            .send_copy(&key(THREAD_ID), MESSAGE_1),
        None
    );
    assert_eq!(before_effects, vec![put_effect(THREAD_ID, FIRST_TEXT)]);
}

#[test]
fn b167_o5_order_send_fails_with_filled_composer_keeps_both_texts_once() {
    let typed = set_thread_text(LocalState::default(), &key(THREAD_ID), FIRST_TEXT);
    let sent = record_send_copy(typed, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    let filled = set_thread_text(sent.clone(), &key(THREAD_ID), SECOND_TEXT);
    let (after_fail, effect) = fail_send(filled.clone(), &key(THREAD_ID), MESSAGE_1);
    assert_eq!(
        effect,
        Some(notice_effect(THREAD_ID, MESSAGE_1, FIRST_TEXT))
    );
    assert_eq!(
        after_fail.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(SECOND_TEXT)
    );
    assert_eq!(
        after_fail
            .thread_texts
            .send_copy(&key(THREAD_ID), MESSAGE_1),
        Some(FIRST_TEXT)
    );
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (after_restart, effects) = resolve_saved_text_on_start(filled, &loaded);
    assert_eq!(
        after_restart.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(SECOND_TEXT)
    );
    assert_eq!(
        after_restart
            .thread_texts
            .send_copy(&key(THREAD_ID), MESSAGE_1),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        effects,
        vec![notice_effect(THREAD_ID, MESSAGE_1, FIRST_TEXT)]
    );
}

#[test]
fn b167_order_person_closes_notice_removes_the_copy_and_keeps_composer_text() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    let closed = dismiss_send_copy(state, &key(THREAD_ID), MESSAGE_1);
    assert_eq!(
        closed.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(SECOND_TEXT)
    );
    assert_eq!(
        closed.thread_texts.send_copy(&key(THREAD_ID), MESSAGE_1),
        None
    );
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (restarted, effects) = resolve_saved_text_on_start(closed, &loaded);
    assert_eq!(
        restarted.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(SECOND_TEXT)
    );
    assert!(effects.is_empty());
}

#[test]
fn b167_order_person_deletes_thread_removes_waiting_copy_and_notice() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    let deleted = delete_thread_texts(state, &key(THREAD_ID));
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (restarted, effects) = resolve_saved_text_on_start(deleted, &loaded);
    assert!(restarted.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert!(effects.is_empty());
}

#[test]
fn b167_b168_waiting_copies_keep_order_after_restart() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_2, SECOND_TEXT);
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (restarted, effects) = resolve_saved_text_on_start(state, &loaded);
    assert_eq!(
        restarted.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        restarted.thread_texts.send_copy(&key(THREAD_ID), MESSAGE_1),
        None
    );
    assert_eq!(
        restarted.thread_texts.send_copy(&key(THREAD_ID), MESSAGE_2),
        Some(SECOND_TEXT)
    );
    assert_eq!(
        effects,
        vec![
            put_effect(THREAD_ID, FIRST_TEXT),
            notice_effect(THREAD_ID, MESSAGE_2, SECOND_TEXT)
        ]
    );
}

#[test]
fn b168_a54_clear_after_recovery_keeps_composer_empty_after_next_restart() {
    let sent = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (recovered, _) = resolve_saved_text_on_start(sent, &loaded);
    let cleared = clear_thread_text(recovered, &key(THREAD_ID));
    let (restarted, effects) = resolve_saved_text_on_start(cleared, &loaded);
    assert_eq!(restarted.thread_texts.unsent_text(&key(THREAD_ID)), None);
    assert!(restarted.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert!(effects.is_empty());
}

#[test]
fn b168_o1_o3_a_copy_waits_until_its_thread_messages_are_loaded() {
    let sent = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let absent = facts_live(ENVIRONMENT_ID, &[], &[], &[]);
    let (waited, effects) = resolve_saved_text_on_start(sent.clone(), &absent);
    assert_eq!(waited, sent);
    assert!(effects.is_empty());
    let other_loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(OTHER_THREAD_ID, &[])]);
    let (waited, effects) = resolve_saved_text_on_start(sent.clone(), &other_loaded);
    assert_eq!(waited, sent);
    assert!(effects.is_empty());
    // A message in the queue of a run counts as held.
    let held = facts_live(
        ENVIRONMENT_ID,
        &[THREAD_ID],
        &[],
        &[(THREAD_ID, &[MESSAGE_1])],
    );
    let (resolved, effects) = resolve_saved_text_on_start(sent.clone(), &held);
    assert!(resolved.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert!(effects.is_empty());
    let loaded_empty = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (restored, effects) = resolve_saved_text_on_start(sent, &loaded_empty);
    assert_eq!(
        restored.thread_texts.unsent_text(&key(THREAD_ID)),
        Some(FIRST_TEXT)
    );
    assert_eq!(
        restored.thread_texts.send_copy(&key(THREAD_ID), MESSAGE_1),
        None
    );
    assert_eq!(effects, vec![put_effect(THREAD_ID, FIRST_TEXT)]);
}

#[test]
fn b168_o2_live_data_changes_only_its_environment() {
    let other_key = ThreadTextKey::new(OTHER_ENVIRONMENT_ID, THREAD_ID);
    let mut state = LocalState::default();
    state = record_send_copy(state, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    state = record_send_copy(state, &other_key, MESSAGE_2, FIRST_TEXT);
    state = set_thread_text(state, &other_key, SECOND_TEXT);
    state = put_draft(
        state,
        promoting_draft_in(OTHER_ENVIRONMENT_ID, NEW_THREAD_ID),
    );
    let facts = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (resolved, effects) = resolve_saved_text_on_start(state.clone(), &facts);
    assert_eq!(
        effects,
        vec![notice_effect(THREAD_ID, MESSAGE_1, FIRST_TEXT)]
    );
    assert_eq!(
        resolved.thread_texts.entries(&other_key),
        state.thread_texts.entries(&other_key)
    );
    assert_eq!(resolved.drafts, state.drafts);
}

#[test]
fn b168_o6_deleted_thread_drops_its_texts_without_effect() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    let state = set_thread_text(state, &key(OTHER_THREAD_ID), SECOND_TEXT);
    let deleted = facts_live(ENVIRONMENT_ID, &[], &[THREAD_ID], &[(THREAD_ID, &[])]);
    let (resolved, effects) = resolve_saved_text_on_start(state, &deleted);
    assert!(resolved.thread_texts.entries(&key(THREAD_ID)).is_empty());
    assert_eq!(
        resolved.thread_texts.unsent_text(&key(OTHER_THREAD_ID)),
        Some(SECOND_TEXT)
    );
    assert!(effects.is_empty());
}

#[test]
fn b168_a_copy_gets_one_notice_offer_in_one_run() {
    let state = record_send_copy(
        LocalState::default(),
        &key(THREAD_ID),
        MESSAGE_1,
        FIRST_TEXT,
    );
    let state = set_thread_text(state, &key(THREAD_ID), SECOND_TEXT);
    let loaded = facts_live(ENVIRONMENT_ID, &[THREAD_ID], &[], &[(THREAD_ID, &[])]);
    let (first, effects) = resolve_saved_text_on_start(state, &loaded);
    assert_eq!(
        effects,
        vec![notice_effect(THREAD_ID, MESSAGE_1, FIRST_TEXT)]
    );
    let copy = first
        .thread_texts
        .entries(&key(THREAD_ID))
        .iter()
        .find(|entry| entry.message_id.as_deref() == Some(MESSAGE_1));
    assert!(copy.is_some_and(|entry| entry.notice_offered));
    let (second, effects) = resolve_saved_text_on_start(first.clone(), &loaded);
    assert_eq!(second, first);
    assert!(effects.is_empty());
    let more = facts_live(
        ENVIRONMENT_ID,
        &[THREAD_ID, OTHER_THREAD_ID],
        &[],
        &[(THREAD_ID, &[]), (OTHER_THREAD_ID, &[])],
    );
    let (third, effects) = resolve_saved_text_on_start(second, &more);
    assert_eq!(third, first);
    assert!(effects.is_empty());
}

#[test]
fn b168_changes_nothing_before_live_data_arrives() {
    let state = put_draft(LocalState::default(), promoting_draft());
    let state = record_send_copy(state, &key(THREAD_ID), MESSAGE_1, FIRST_TEXT);
    let facts = LiveDataFacts::not_live(ENVIRONMENT_ID);
    let (next, effects) = resolve_saved_text_on_start(state.clone(), &facts);
    assert_eq!(next, state);
    assert!(effects.is_empty());
}

#[test]
fn b168_promoting_draft_returns_to_saved_or_is_removed() {
    let state = put_draft(LocalState::default(), promoting_draft());
    let empty = facts_live(ENVIRONMENT_ID, &[], &[], &[]);
    let (saved, saved_effects) = resolve_saved_text_on_start(state.clone(), &empty);
    let draft = saved.drafts.get(DRAFT_ID).expect("draft returns to Saved");
    assert_eq!(draft.text, FIRST_TEXT);
    assert!(draft.promotion_target.is_none());
    assert!(draft.first_message_id.is_none());
    assert!(saved_effects.is_empty());
    let held = facts_live(ENVIRONMENT_ID, &[NEW_THREAD_ID], &[], &[]);
    let (accepted, accepted_effects) = resolve_saved_text_on_start(state.clone(), &held);
    assert!(accepted.drafts.is_empty());
    assert!(accepted_effects.is_empty());
    let deleted = facts_live(ENVIRONMENT_ID, &[], &[NEW_THREAD_ID], &[]);
    let (removed, removed_effects) = resolve_saved_text_on_start(state, &deleted);
    assert!(removed.drafts.is_empty());
    assert!(removed_effects.is_empty());
}
