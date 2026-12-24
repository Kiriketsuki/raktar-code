use super::*;
use crate::local_state::{PromotionTarget, ThreadTextEntry};
use crate::saved_text::{record_send_copy, set_thread_text};

const BASE_MS: i64 = 10_000;
const ENV_A: &str = "env-a";
const ENV_B: &str = "env-b";

fn sample_draft(id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENV_A.to_string(),
        project_id: "p1".to_string(),
        created_at_ms: 1_000,
        text: text.to_string(),
        configured_provider: Some("acp-one".to_string()),
        model: Some("model-alpha".to_string()),
        permission_mode: Some("accept_edits".to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn state_with_drafts(drafts: Vec<Draft>) -> LocalState {
    let mut state = LocalState::default();
    for draft in drafts {
        state.drafts.insert(draft.draft_id.clone(), draft);
    }
    state
}

fn key(env: &str, thread: &str) -> ThreadTextKey {
    ThreadTextKey::new(env, thread)
}

#[test]
fn b70_b71_a36_discard_draft_removes_immediately_and_undo_restores_with_choices() {
    let draft = sample_draft("d1", "hello world");
    let state = state_with_drafts(vec![draft.clone()]);
    let discarded = discard_draft(state, DiscardUndoState::new(), "d1", None, false, BASE_MS);
    assert!(discarded.discarded);
    assert!(!discarded.open_draft_discarded);
    assert!(!discarded.state.drafts.contains_key("d1"));
    assert_eq!(discarded.undo.count(), 1);
    assert_eq!(
        discarded.undo.expires_at_ms(),
        Some(BASE_MS + DISCARD_UNDO_DURATION_MS)
    );

    let restored = apply_undo(discarded.state, discarded.undo, BASE_MS + 4_999);
    assert!(restored.undo.is_empty());
    assert!(restored.conflicts.is_empty());
    assert_eq!(restored.restored_draft_ids, vec!["d1".to_string()]);
    assert_eq!(restored.state.drafts.get("d1"), Some(&draft));
}

#[test]
fn b70_a36_discard_open_draft_marks_home_route_and_keeps_new_empty_draft_separate() {
    let draft = sample_draft("d1", "open draft body");
    let state = state_with_drafts(vec![draft.clone()]);
    let discarded = discard_draft(
        state,
        DiscardUndoState::new(),
        "d1",
        Some("d1"),
        false,
        BASE_MS,
    );
    assert!(discarded.discarded);
    assert!(discarded.open_draft_discarded);
    assert!(!discarded.state.drafts.contains_key("d1"));

    // Home opens a new empty draft with another id, and the person types into it (A39).
    let mut with_other = discarded.state;
    let other = sample_draft("d2", "new draft text");
    with_other.drafts.insert("d2".to_string(), other.clone());

    let restored = apply_undo(with_other, discarded.undo, BASE_MS + 2_000);
    assert!(restored.conflicts.is_empty());
    assert_eq!(restored.state.drafts.get("d1"), Some(&draft));
    assert_eq!(restored.state.drafts.get("d2"), Some(&other));
}

#[test]
fn b71_a36_second_discard_resets_five_seconds_for_all_and_one_undo_restores_all() {
    let d1 = sample_draft("d1", "first draft");
    let d2 = sample_draft("d2", "second draft");
    let state = state_with_drafts(vec![d1.clone(), d2.clone()]);

    let first = discard_draft(state, DiscardUndoState::new(), "d1", None, false, BASE_MS);
    let second = discard_draft(first.state, first.undo, "d2", None, false, BASE_MS + 3_000);
    assert!(second.discarded);
    assert_eq!(second.undo.count(), 2);
    assert_eq!(
        second.undo.expires_at_ms(),
        Some(BASE_MS + 3_000 + DISCARD_UNDO_DURATION_MS)
    );

    // At BASE_MS + 6_000 (past d1's original 5s, within d2's 5s), BOTH are still undoable.
    let still_active = expire_undo(second.undo.clone(), BASE_MS + 6_000);
    assert_eq!(still_active.count(), 2);

    let restored = apply_undo(second.state, still_active, BASE_MS + 7_999);
    assert!(restored.conflicts.is_empty());
    assert_eq!(restored.state.drafts.get("d1"), Some(&d1));
    assert_eq!(restored.state.drafts.get("d2"), Some(&d2));
}

#[test]
fn b71_expiry_at_exact_five_seconds_drops_all_discarded_items() {
    let state = state_with_drafts(vec![sample_draft("d1", "temp")]);
    let discarded = discard_draft(state, DiscardUndoState::new(), "d1", None, false, BASE_MS);
    assert_eq!(discarded.undo.remaining_ms(BASE_MS + 2_000), Some(3_000));
    assert_eq!(discarded.undo.remaining_ms(BASE_MS + 5_000), Some(0));

    let expired = expire_undo(discarded.undo.clone(), BASE_MS + DISCARD_UNDO_DURATION_MS);
    assert!(expired.is_empty());
    assert_eq!(expired.expires_at_ms(), None);

    let late_undo = apply_undo(
        discarded.state,
        discarded.undo,
        BASE_MS + DISCARD_UNDO_DURATION_MS,
    );
    assert!(late_undo.restored_draft_ids.is_empty());
    assert!(!late_undo.state.drafts.contains_key("d1"));
}

#[test]
fn b71_second_discard_in_same_composer_replaces_first_and_keeps_other() {
    let t1 = key(ENV_A, "t1");
    let d1 = sample_draft("d1", "keep me too");
    let mut state = state_with_drafts(vec![d1.clone()]);
    state = set_thread_text(state, &t1, "first attempt");

    let first = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    let with_d1 = discard_draft(first.state, first.undo, "d1", None, false, BASE_MS + 1_000);
    let retyped = set_thread_text(with_d1.state, &t1, "second attempt");
    let second = discard_thread_text(retyped, with_d1.undo, &t1, None, false, BASE_MS + 2_000);
    assert_eq!(second.undo.count(), 2);

    let restored = apply_undo(second.state, second.undo, BASE_MS + 3_000);
    assert!(restored.conflicts.is_empty());
    assert_eq!(restored.state.drafts.get("d1"), Some(&d1));
    assert_eq!(
        restored.state.thread_texts.unsent_text(&t1),
        Some("second attempt")
    );
}

#[test]
fn b71_b72_a36_undo_with_new_text_keeps_new_text_reports_conflict_and_restores_others() {
    let t1 = key(ENV_A, "t1");
    let d1 = sample_draft("d1", "draft survives conflict");
    let mut state = state_with_drafts(vec![d1.clone()]);
    state = set_thread_text(state, &t1, "old thread note");

    let first = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    let second = discard_draft(first.state, first.undo, "d1", None, false, BASE_MS + 1_000);
    let with_new_text = set_thread_text(second.state, &t1, "fresh text typed later");

    let restored = apply_undo(with_new_text, second.undo, BASE_MS + 2_000);
    assert_eq!(
        restored.state.thread_texts.unsent_text(&t1),
        Some("fresh text typed later")
    );
    assert_eq!(restored.state.drafts.get("d1"), Some(&d1));
    assert_eq!(
        restored.conflicts,
        vec![UndoConflict {
            target: DiscardTarget::Thread { key: t1 }
        }]
    );
    assert!(restored.restored_thread_texts.is_empty());
    assert_eq!(restored.restored_draft_ids, vec!["d1".to_string()]);
}

#[test]
fn z10_open_draft_with_choice_and_no_text_puts_nothing_in_undo() {
    let mut empty_choice = sample_draft("d-empty", "");
    empty_choice.permission_mode = Some("accept_edits".to_string());
    let state = state_with_drafts(vec![empty_choice]);
    let discarded = discard_draft(
        state,
        DiscardUndoState::new(),
        "d-empty",
        Some("d-empty"),
        false,
        BASE_MS,
    );
    assert!(discarded.discarded);
    assert!(discarded.open_draft_discarded);
    assert!(!discarded.state.drafts.contains_key("d-empty"));
    assert!(discarded.undo.is_empty());

    let restored = apply_undo(discarded.state, discarded.undo, BASE_MS + 1_000);
    assert!(restored.restored_draft_ids.is_empty());
    assert!(restored.state.drafts.is_empty());
}

#[test]
fn b72_thread_draft_mark_shows_while_sending_and_hides_only_discard_control() {
    let t1 = key(ENV_A, "t1");
    let state = set_thread_text(LocalState::default(), &t1, "unsent");
    assert!(thread_has_draft_mark(&state.thread_texts, &t1, false));
    assert!(!thread_has_draft_mark(&state.thread_texts, &t1, true));
    assert!(thread_can_discard_text(true, false));
    assert!(!thread_can_discard_text(true, true));
    assert!(!thread_can_discard_text(false, false));

    let blank = set_thread_text(LocalState::default(), &t1, "   \n\t");
    assert!(!thread_has_draft_mark(&blank.thread_texts, &t1, false));

    let open_attempt = discard_thread_text(
        state.clone(),
        DiscardUndoState::new(),
        &t1,
        Some(&t1),
        false,
        BASE_MS,
    );
    assert!(!open_attempt.discarded);
    assert_eq!(
        open_attempt.state.thread_texts.unsent_text(&t1),
        Some("unsent")
    );
}

#[test]
fn rule9_promoting_draft_and_in_flight_thread_text_cannot_be_discarded() {
    let mut promoting = sample_draft("d-prom", "on the way");
    promoting.promotion_target = Some(PromotionTarget {
        environment_id: ENV_A.to_string(),
        thread_id: "t-new".to_string(),
    });
    let state = state_with_drafts(vec![promoting.clone()]);
    let res = discard_draft(
        state,
        DiscardUndoState::new(),
        "d-prom",
        None,
        false,
        BASE_MS,
    );
    assert!(!res.discarded);
    assert_eq!(res.state.drafts.get("d-prom"), Some(&promoting));
    assert!(res.undo.is_empty());

    let sending_draft = sample_draft("d-send", "starting send");
    let state = state_with_drafts(vec![sending_draft.clone()]);
    let res = discard_draft(
        state,
        DiscardUndoState::new(),
        "d-send",
        None,
        true,
        BASE_MS,
    );
    assert!(!res.discarded);
    assert_eq!(res.state.drafts.get("d-send"), Some(&sending_draft));

    let t1 = key(ENV_A, "t1");
    let state = set_thread_text(LocalState::default(), &t1, "about to send");
    let res = discard_thread_text(state, DiscardUndoState::new(), &t1, None, true, BASE_MS);
    assert!(!res.discarded);
    assert_eq!(
        res.state.thread_texts.unsent_text(&t1),
        Some("about to send")
    );
}

#[test]
fn rule9_thread_discard_keeps_in_flight_send_copy_intact() {
    let t1 = key(ENV_A, "t1");
    let state = record_send_copy(LocalState::default(), &t1, "msg-1", "already sent");
    let state = set_thread_text(state, &t1, "next unsent note");
    let res = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    assert!(res.discarded);
    assert_eq!(res.state.thread_texts.unsent_text(&t1), None);
    assert_eq!(
        res.state.thread_texts.send_copy(&t1, "msg-1"),
        Some("already sent")
    );

    // Undo restores the unsent note without disturbing the send copy.
    let restored = apply_undo(res.state, res.undo, BASE_MS + 1_000);
    assert_eq!(
        restored.state.thread_texts.unsent_text(&t1),
        Some("next unsent note")
    );
    assert_eq!(
        restored.state.thread_texts.send_copy(&t1, "msg-1"),
        Some("already sent")
    );
    assert_eq!(
        restored.restored_thread_texts,
        vec![(t1, "next unsent note".to_string())]
    );
}

#[test]
fn rule9_send_after_discard_prunes_sent_target_from_undo_only() {
    let t1 = key(ENV_A, "t1");
    let d1 = sample_draft("d1", "other draft");
    let mut state = state_with_drafts(vec![d1.clone()]);
    state = set_thread_text(state, &t1, "discarded then sent");

    let first = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    let second = discard_draft(first.state, first.undo, "d1", None, false, BASE_MS + 500);
    let pruned = prune_on_send(second.undo, &DiscardTarget::Thread { key: t1.clone() });
    assert_eq!(pruned.count(), 1);

    let restored = apply_undo(second.state, pruned, BASE_MS + 1_000);
    assert_eq!(restored.state.thread_texts.unsent_text(&t1), None);
    assert_eq!(restored.state.drafts.get("d1"), Some(&d1));
}

#[test]
fn rule9_remote_thread_delete_and_env_identity_change_prune_undo() {
    let t1 = key(ENV_A, "t1");
    let t2 = key(ENV_A, "t2");
    let mut state = state_with_drafts(vec![sample_draft("d1", "draft a")]);
    state = set_thread_text(state, &t1, "text one");
    state = set_thread_text(state, &t2, "text two");

    let a = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    let b = discard_thread_text(a.state, a.undo, &t2, None, false, BASE_MS + 100);
    let c = discard_draft(b.state, b.undo, "d1", None, false, BASE_MS + 200);
    assert_eq!(c.undo.count(), 3);

    // Catalog update drops t1 (deleted by another client) while t2 remains live.
    let live: BTreeSet<String> = ["t2".to_string()].into_iter().collect();
    let after_delete = prune_missing_threads(c.undo, ENV_A, &live);
    assert_eq!(after_delete.count(), 2);

    // Direct absent notification drops t2 too.
    let after_absent = prune_deleted_thread(after_delete, &t2);
    assert_eq!(after_absent.count(), 1);

    // Environment identity change (14 B161) clears everything for ENV_A.
    let other_env_kept = prune_environment(after_absent.clone(), ENV_B);
    assert_eq!(other_env_kept.count(), 1);
    let cleared = prune_environment(after_absent, ENV_A);
    assert!(cleared.is_empty());
    assert_eq!(cleared.expires_at_ms(), None);
}

#[test]
fn rule11_debug_form_contains_no_person_text() {
    let secret = "private prompt sentence 987654";
    let t1 = key(ENV_A, "t1");
    let mut state = state_with_drafts(vec![sample_draft("d1", secret)]);
    state = set_thread_text(state, &t1, secret);

    let first = discard_draft(state, DiscardUndoState::new(), "d1", None, false, BASE_MS);
    let second = discard_thread_text(first.state, first.undo, &t1, None, false, BASE_MS + 100);
    let debug_undo = format!("{:?}", second.undo);
    assert!(!debug_undo.contains(secret));
    assert!(debug_undo.contains("text_len"));

    let restored = apply_undo(second.state, second.undo, BASE_MS + 200);
    let debug_outcome = format!("{:?}", restored);
    assert!(!debug_outcome.contains(secret));
}

#[test]
fn keyboard_focus_after_discard_picks_next_row_else_previous_else_undo() {
    let rows = vec![
        "draft-row:d1".to_string(),
        "draft-row:d2".to_string(),
        "thread-row:t1".to_string(),
    ];
    assert_eq!(
        focus_after_discard(&rows, "draft-row:d1", true),
        SidebarFocusAfterDiscard::Row("draft-row:d2".to_string())
    );
    assert_eq!(
        focus_after_discard(&rows, "draft-row:d2", true),
        SidebarFocusAfterDiscard::Row("thread-row:t1".to_string())
    );
    assert_eq!(
        focus_after_discard(&rows, "thread-row:t1", true),
        SidebarFocusAfterDiscard::Row("draft-row:d2".to_string())
    );
    assert_eq!(
        focus_after_discard(&rows, "thread-row:t1", false),
        SidebarFocusAfterDiscard::Row("thread-row:t1".to_string())
    );
    let single = vec!["draft-row:d1".to_string()];
    assert_eq!(
        focus_after_discard(&single, "draft-row:d1", true),
        SidebarFocusAfterDiscard::UndoControl
    );
    assert_eq!(
        focus_after_discard(&[], "draft-row:d1", true),
        SidebarFocusAfterDiscard::UndoControl
    );
}

#[test]
fn b71_only_send_copy_entry_counts_as_no_unsent_text_for_discard_or_conflict() {
    let t1 = key(ENV_A, "t1");
    let mut state = LocalState::default();
    state
        .thread_texts
        .environments
        .entry(ENV_A.to_string())
        .or_default()
        .insert(
            "t1".to_string(),
            vec![ThreadTextEntry {
                text: "in flight".to_string(),
                message_id: Some("m1".to_string()),
                notice_offered: false,
                sent_this_run: true,
            }],
        );
    assert!(!thread_has_draft_mark(&state.thread_texts, &t1, false));
    let res = discard_thread_text(state, DiscardUndoState::new(), &t1, None, false, BASE_MS);
    assert!(!res.discarded);
}
