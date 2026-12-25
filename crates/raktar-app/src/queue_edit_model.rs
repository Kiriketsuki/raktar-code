//! Pure state machine for editing and removing queued messages of spec 13.
//!
//! Covers spec 13 B28 to B34, B48 to B50, B57, E1 to E3, E16, E17 and E19.
//!
//! Choice for a lost answer on update (no reply / transport break):
//! A lost answer is not a server refusal, so it does not show the standing E19
//! refusal notice. Instead the edit returns from Updating to Editing with its
//! draft text intact, shows a timed notice that the server did not confirm the
//! update, and remembers the command id and submitted text of the lost call.
//! When the person saves the exact same text again, the app reuses that command
//! id so the server's repeat-safe command record (spec 13 E15) prevents double
//! work. When the person changes the text before saving again, the app uses a
//! fresh command id so the new text is not masked by an earlier stored reply.
//!
//! Lifecycle events handled during an open edit:
//! 1. Thread or route change: the edit closes, the standing notice clears, and
//!    the pre-edit unsent text stays saved for the old thread.
//! 2. Deleted thread: the edit, standing notice and pending removes clear with
//!    no B50 notice and no write to unsent text.
//! 3. New environment identity: all edit, notice and remove state for the old
//!    environment clears immediately.
//! 4. Stop or Emergency stop: queued runs stay queued (held), so the open edit
//!    stays open and usable (spec 13 B21 and E16).
//! 5. App close or restart: edited text is never written to saved unsent text
//!    during the edit (only when B50 moves it), so a restart restores the
//!    pre-edit unsent text. After a server restart, a run that stays queued
//!    keeps the edit open, while a run that left the queue ends via B50.

mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::composer_model::{TextCheck, text_check, trimmed_send_text};
use crate::composer_texts;
use crate::control_pictures::control_pictures;
use crate::local_state::ThreadTextKey;
use crate::notices::NoticeKind;
use crate::queue_model::{QueuedMessageRow, focus_candidates_after_remove};
use crate::queue_texts;

pub use types::{
    B50Outcome, QueueEditAction, QueueEditButtonState, QueueEditNotice, QueueEditOutcome,
    QueueRemoveOutcome, map_edit_reply_error, map_remove_reply_error, resolve_b50,
};

#[derive(Clone, PartialEq, Eq)]
struct LostEditAttempt {
    command_id: String,
    submitted_text: String,
}

#[derive(Clone, PartialEq, Eq)]
struct ActiveEdit {
    key: ThreadTextKey,
    run_id: String,
    original_text: String,
    draft_text: String,
    last_lost: Option<LostEditAttempt>,
}

#[derive(Clone, PartialEq, Eq)]
struct UpdatingEdit {
    edit: ActiveEdit,
    command_id: String,
    attempt_id: u64,
    submitted_text: String,
    left_queue: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum EditPhase {
    Idle,
    Editing(ActiveEdit),
    Updating(UpdatingEdit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingRemove {
    key: ThreadTextKey,
    command_id: String,
    by_keyboard: bool,
    old_run_ids: Vec<String>,
    accepted: bool,
}

/// Pure state machine for queue edit, remove, B50 and E19.
#[derive(Clone, PartialEq, Eq)]
pub struct QueueEditModel {
    phase: EditPhase,
    notice: Option<QueueEditNotice>,
    removing: BTreeMap<String, PendingRemove>,
    next_edit_attempt: u64,
}

impl Default for QueueEditModel {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for QueueEditModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phase_name = match &self.phase {
            EditPhase::Idle => "Idle",
            EditPhase::Editing(_) => "Editing",
            EditPhase::Updating(_) => "Updating",
        };
        formatter
            .debug_struct("QueueEditModel")
            .field("phase", &phase_name)
            .field("has_notice", &self.notice.is_some())
            .field("removing_count", &self.removing.len())
            .finish()
    }
}

impl QueueEditModel {
    pub fn new() -> Self {
        Self {
            phase: EditPhase::Idle,
            notice: None,
            removing: BTreeMap::new(),
            next_edit_attempt: 0,
        }
    }

    pub fn is_editing(&self) -> bool {
        !matches!(self.phase, EditPhase::Idle)
    }

    pub fn is_editing_thread(&self, key: &ThreadTextKey) -> bool {
        self.active_edit().is_some_and(|edit| edit.key == *key)
    }

    pub fn editing_run_id(&self, key: &ThreadTextKey) -> Option<&str> {
        self.active_edit()
            .filter(|edit| edit.key == *key)
            .map(|edit| edit.run_id.as_str())
    }

    pub fn is_updating(&self) -> bool {
        matches!(self.phase, EditPhase::Updating(_))
    }

    pub fn is_removing(&self, run_id: &str) -> bool {
        self.removing.contains_key(run_id)
    }

    pub fn removing_ids(&self) -> BTreeSet<String> {
        self.removing.keys().cloned().collect()
    }

    pub fn standing_notice(&self, thread_id: &str) -> Option<&QueueEditNotice> {
        self.notice
            .as_ref()
            .filter(|notice| notice.thread_id == thread_id)
    }

    pub fn composer_button(
        &self,
        key: &ThreadTextKey,
        check: TextCheck,
        connected: bool,
        can_operate: bool,
    ) -> Option<QueueEditButtonState> {
        if !self.is_editing_thread(key) {
            return None;
        }
        if self.is_updating() {
            return Some(QueueEditButtonState {
                label: queue_texts::SAVING_LABEL,
                aria_label: queue_texts::SAVE_ARIA_LABEL,
                enabled: false,
                disabled_reason: Some(queue_texts::SAVE_DISABLED_UPDATING.to_string()),
                updating: true,
            });
        }
        let disabled_reason = match check {
            TextCheck::Empty => Some(queue_texts::SAVE_DISABLED_BLANK.to_string()),
            TextCheck::TooLong { excess } => Some(queue_texts::too_long_update_reason(excess)),
            TextCheck::Ok if !can_operate => Some(composer_texts::SEND_DISABLED_SCOPE.to_string()),
            TextCheck::Ok if !connected => {
                Some(composer_texts::SEND_DISABLED_CONNECTION.to_string())
            }
            TextCheck::Ok => None,
        };
        Some(QueueEditButtonState {
            label: queue_texts::SAVE_LABEL,
            aria_label: queue_texts::SAVE_ARIA_LABEL,
            enabled: disabled_reason.is_none(),
            disabled_reason,
            updating: false,
        })
    }

    pub fn start_edit(
        &mut self,
        key: ThreadTextKey,
        row: &QueuedMessageRow,
    ) -> Vec<QueueEditAction> {
        if self.is_updating() || self.is_removing(&row.run_id) {
            return Vec::new();
        }
        self.notice = None;
        let next_text = row.text.clone();
        self.phase = EditPhase::Editing(ActiveEdit {
            key: key.clone(),
            run_id: row.run_id.clone(),
            original_text: next_text.clone(),
            draft_text: next_text.clone(),
            last_lost: None,
        });
        vec![QueueEditAction::SetComposerText {
            key,
            text: next_text,
            persist_unsent: false,
            focus: true,
        }]
    }

    pub fn on_text_changed(&mut self, text: &str) {
        match &mut self.phase {
            EditPhase::Editing(edit) => edit.draft_text = text.to_string(),
            EditPhase::Updating(updating) => updating.edit.draft_text = text.to_string(),
            EditPhase::Idle => {}
        }
    }

    pub fn cancel_edit(&mut self) -> Vec<QueueEditAction> {
        if !matches!(self.phase, EditPhase::Editing(_)) {
            return Vec::new();
        }
        let EditPhase::Editing(edit) = std::mem::replace(&mut self.phase, EditPhase::Idle) else {
            return Vec::new();
        };
        self.notice = None;
        vec![QueueEditAction::RestoreSavedUnsent {
            key: edit.key,
            focus: true,
        }]
    }

    pub fn submit_edit(
        &mut self,
        connected: bool,
        can_operate: bool,
        mut make_command_id: impl FnMut() -> Result<String, String>,
    ) -> Vec<QueueEditAction> {
        let EditPhase::Editing(edit) = &self.phase else {
            return Vec::new();
        };
        if !connected || !can_operate || text_check(&edit.draft_text) != TextCheck::Ok {
            return Vec::new();
        }
        let submitted_text = trimmed_send_text(&edit.draft_text);
        let command_id = match reuse_lost_command_id(edit.last_lost.as_ref(), &submitted_text) {
            Some(existing) => existing,
            None => match make_command_id() {
                Ok(id) => id,
                Err(reason) => {
                    return vec![QueueEditAction::PushTimedNotice {
                        id: queue_texts::QUEUE_COMMAND_ID_NOTICE_ID.to_string(),
                        kind: NoticeKind::Error,
                        text: queue_texts::command_id_failed_text(&reason),
                        reason: non_empty_reason(&reason),
                    }];
                }
            },
        };
        let EditPhase::Editing(mut edit) = std::mem::replace(&mut self.phase, EditPhase::Idle)
        else {
            return Vec::new();
        };
        edit.last_lost = None;
        self.next_edit_attempt = self.next_edit_attempt.wrapping_add(1);
        let attempt_id = self.next_edit_attempt;
        let thread_id = edit.key.thread_id.clone();
        let run_id = edit.run_id.clone();
        self.phase = EditPhase::Updating(UpdatingEdit {
            edit,
            command_id: command_id.clone(),
            attempt_id,
            submitted_text: submitted_text.clone(),
            left_queue: false,
        });
        vec![QueueEditAction::SendEdit {
            command_id,
            attempt_id,
            thread_id,
            run_id,
            text: submitted_text,
        }]
    }

    pub fn on_edit_reply(
        &mut self,
        command_id: &str,
        attempt_id: u64,
        outcome: QueueEditOutcome,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        let matches_updating = matches!(
            &self.phase,
            EditPhase::Updating(updating)
                if updating.command_id == command_id
                    && (updating.attempt_id == attempt_id
                        || matches!(outcome, QueueEditOutcome::Accepted))
        );
        if matches_updating {
            let EditPhase::Updating(updating) = std::mem::replace(&mut self.phase, EditPhase::Idle)
            else {
                return Vec::new();
            };
            return self.finish_updating_edit(updating, outcome, saved_unsent);
        }
        self.finish_late_accepted_edit(command_id, outcome, saved_unsent)
    }

    fn finish_late_accepted_edit(
        &mut self,
        command_id: &str,
        outcome: QueueEditOutcome,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        if !matches!(outcome, QueueEditOutcome::Accepted) {
            return Vec::new();
        }
        let matches = matches!(
            &self.phase,
            EditPhase::Editing(edit)
                if edit.last_lost.as_ref().is_some_and(|lost| lost.command_id == command_id)
        );
        if !matches {
            return Vec::new();
        }
        let EditPhase::Editing(mut edit) = std::mem::replace(&mut self.phase, EditPhase::Idle)
        else {
            return Vec::new();
        };
        let submitted_text = edit
            .last_lost
            .take()
            .map(|lost| lost.submitted_text)
            .unwrap_or_default();
        self.notice = None;
        edit.original_text = submitted_text.clone();
        if trimmed_send_text(&edit.draft_text) != submitted_text {
            self.phase = EditPhase::Editing(edit);
            return Vec::new();
        }
        finish_with_b50(edit, true, saved_unsent)
    }

    fn finish_updating_edit(
        &mut self,
        mut updating: UpdatingEdit,
        outcome: QueueEditOutcome,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        match outcome {
            QueueEditOutcome::Accepted => {
                self.notice = None;
                let typed_more =
                    trimmed_send_text(&updating.edit.draft_text) != updating.submitted_text;
                updating.edit.original_text = updating.submitted_text;
                updating.edit.last_lost = None;
                if !typed_more {
                    return finish_with_b50(updating.edit, true, saved_unsent);
                }
                if updating.left_queue {
                    return finish_with_b50(updating.edit, false, saved_unsent);
                }
                self.phase = EditPhase::Editing(updating.edit);
                Vec::new()
            }
            QueueEditOutcome::ThreadDeleted => {
                self.notice = None;
                self.removing
                    .retain(|_, entry| entry.key != updating.edit.key);
                vec![QueueEditAction::ClearComposer {
                    key: updating.edit.key,
                }]
            }
            QueueEditOutcome::Refused { reason, left_queue } => {
                if updating.left_queue || left_queue {
                    self.notice = None;
                    return finish_with_b50(updating.edit, false, saved_unsent);
                }
                self.notice = Some(build_standing_notice(
                    &updating.edit.key.thread_id,
                    &updating.edit.run_id,
                    &reason,
                ));
                updating.edit.last_lost = None;
                self.phase = EditPhase::Editing(updating.edit);
                Vec::new()
            }
            QueueEditOutcome::LostAnswer { .. } => self.handle_lost_edit(updating, saved_unsent),
        }
    }

    fn handle_lost_edit(
        &mut self,
        updating: UpdatingEdit,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        if updating.left_queue {
            self.notice = None;
            return finish_with_b50(updating.edit, false, saved_unsent);
        }
        let mut edit = updating.edit;
        edit.last_lost = Some(LostEditAttempt {
            command_id: updating.command_id,
            submitted_text: updating.submitted_text,
        });
        self.phase = EditPhase::Editing(edit);
        vec![QueueEditAction::PushTimedNotice {
            id: queue_texts::EDIT_LOST_NOTICE_ID.to_string(),
            kind: NoticeKind::Warning,
            text: queue_texts::EDIT_LOST_NOTICE_TEXT.to_string(),
            reason: None,
        }]
    }

    pub fn request_remove(
        &mut self,
        key: &ThreadTextKey,
        run_id: &str,
        queue: &[QueuedMessageRow],
        by_keyboard: bool,
        connected: bool,
        mut make_command_id: impl FnMut() -> Result<String, String>,
    ) -> Vec<QueueEditAction> {
        if !connected || self.removing.contains_key(run_id) {
            return Vec::new();
        }
        if self.editing_run_id(key) == Some(run_id) || !queue.iter().any(|row| row.run_id == run_id)
        {
            return Vec::new();
        }
        let command_id = match make_command_id() {
            Ok(id) => id,
            Err(reason) => {
                return vec![QueueEditAction::PushTimedNotice {
                    id: queue_texts::QUEUE_COMMAND_ID_NOTICE_ID.to_string(),
                    kind: NoticeKind::Error,
                    text: queue_texts::command_id_failed_text(&reason),
                    reason: non_empty_reason(&reason),
                }];
            }
        };
        let old_run_ids = queue.iter().map(|row| row.run_id.clone()).collect();
        self.removing.insert(
            run_id.to_string(),
            PendingRemove {
                key: key.clone(),
                command_id: command_id.clone(),
                by_keyboard,
                old_run_ids,
                accepted: false,
            },
        );
        vec![QueueEditAction::SendRemove {
            command_id,
            thread_id: key.thread_id.clone(),
            run_id: run_id.to_string(),
        }]
    }

    pub fn on_remove_reply(
        &mut self,
        command_id: &str,
        outcome: QueueRemoveOutcome,
    ) -> Vec<QueueEditAction> {
        let Some(run_id) = self
            .removing
            .iter()
            .find_map(|(run_id, entry)| (entry.command_id == command_id).then(|| run_id.clone()))
        else {
            return Vec::new();
        };
        match outcome {
            QueueRemoveOutcome::Accepted | QueueRemoveOutcome::LeftQueue => {
                if let Some(entry) = self.removing.get_mut(&run_id) {
                    entry.accepted = true;
                }
                Vec::new()
            }
            QueueRemoveOutcome::ScopeDenied => {
                self.removing.remove(&run_id);
                Vec::new()
            }
            QueueRemoveOutcome::Refused { reason } | QueueRemoveOutcome::LostAnswer { reason } => {
                self.removing.remove(&run_id);
                vec![QueueEditAction::PushTimedNotice {
                    id: queue_texts::REMOVE_FAILED_NOTICE_ID.to_string(),
                    kind: NoticeKind::Error,
                    text: queue_texts::remove_failed_text(&reason),
                    reason: non_empty_reason(&reason),
                }]
            }
        }
    }

    pub fn on_queue_updated(
        &mut self,
        key: &ThreadTextKey,
        queue: &[QueuedMessageRow],
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        let mut actions = Vec::new();
        let new_run_ids: Vec<String> = queue.iter().map(|row| row.run_id.clone()).collect();
        let present: BTreeSet<&str> = new_run_ids.iter().map(String::as_str).collect();
        actions.extend(self.reconcile_removing(key, &new_run_ids, &present));
        actions.extend(self.reconcile_edit_with_queue(key, &present, saved_unsent));
        actions
    }

    pub fn on_connection_changed(
        &mut self,
        connected: bool,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        if connected {
            return Vec::new();
        }
        let lost_removes = self
            .removing
            .values()
            .filter(|entry| !entry.accepted)
            .count();
        self.removing.retain(|_, entry| entry.accepted);
        let mut actions = Vec::new();
        if lost_removes > 0 {
            actions.push(QueueEditAction::PushTimedNotice {
                id: queue_texts::REMOVE_FAILED_NOTICE_ID.to_string(),
                kind: NoticeKind::Error,
                text: queue_texts::remove_failed_text(composer_texts::SEND_DISABLED_CONNECTION),
                reason: Some(composer_texts::SEND_DISABLED_CONNECTION.to_string()),
            });
        }
        let active_call = match &self.phase {
            EditPhase::Updating(updating) => {
                Some((updating.command_id.clone(), updating.attempt_id))
            }
            _ => None,
        };
        if let Some((command_id, attempt_id)) = active_call {
            actions.extend(self.on_edit_reply(
                &command_id,
                attempt_id,
                QueueEditOutcome::LostAnswer {
                    reason: composer_texts::SEND_DISABLED_CONNECTION.to_string(),
                },
                saved_unsent,
            ));
        }
        actions
    }

    pub fn close_standing_notice(&mut self) {
        self.notice = None;
    }

    pub fn on_thread_changed(&mut self, next_key: Option<&ThreadTextKey>) -> Vec<QueueEditAction> {
        let Some(old_key) = self.active_edit().map(|edit| edit.key.clone()) else {
            return Vec::new();
        };
        if next_key == Some(&old_key) {
            return Vec::new();
        }
        self.phase = EditPhase::Idle;
        self.notice = None;
        vec![QueueEditAction::ClearComposer { key: old_key }]
    }

    pub fn on_thread_deleted(&mut self, key: &ThreadTextKey) -> Vec<QueueEditAction> {
        let mut actions = Vec::new();
        if self.active_edit().is_some_and(|edit| edit.key == *key) {
            self.phase = EditPhase::Idle;
            self.notice = None;
            actions.push(QueueEditAction::ClearComposer { key: key.clone() });
        }
        self.removing.retain(|_, entry| entry.key != *key);
        actions
    }

    pub fn drop_thread_removes(&mut self, thread_id: &str) {
        self.removing
            .retain(|_, entry| entry.key.thread_id != thread_id);
    }

    pub fn prune_removes_not_in(
        &mut self,
        environment_id: &str,
        live_threads: &BTreeSet<&str>,
        open_thread: Option<&str>,
    ) {
        self.removing.retain(|_, entry| {
            entry.key.environment_id != environment_id
                || live_threads.contains(entry.key.thread_id.as_str())
                || open_thread == Some(entry.key.thread_id.as_str())
        });
    }

    pub fn on_environment_identity_changed(
        &mut self,
        old_environment_id: &str,
    ) -> Vec<QueueEditAction> {
        let mut actions = Vec::new();
        if let Some(key) = self
            .active_edit()
            .filter(|edit| edit.key.environment_id == old_environment_id)
            .map(|edit| edit.key.clone())
        {
            self.phase = EditPhase::Idle;
            self.notice = None;
            actions.push(QueueEditAction::ClearComposer { key });
        }
        self.removing
            .retain(|_, entry| entry.key.environment_id != old_environment_id);
        actions
    }

    fn active_edit(&self) -> Option<&ActiveEdit> {
        match &self.phase {
            EditPhase::Idle => None,
            EditPhase::Editing(edit) => Some(edit),
            EditPhase::Updating(updating) => Some(&updating.edit),
        }
    }

    fn reconcile_removing(
        &mut self,
        key: &ThreadTextKey,
        new_run_ids: &[String],
        present: &BTreeSet<&str>,
    ) -> Vec<QueueEditAction> {
        let vanished: Vec<String> = self
            .removing
            .iter()
            .filter(|(run_id, entry)| entry.key == *key && !present.contains(run_id.as_str()))
            .map(|(run_id, _)| run_id.clone())
            .collect();
        let mut actions = Vec::new();
        for run_id in vanished {
            if let Some(entry) = self.removing.remove(&run_id)
                && entry.by_keyboard
            {
                let plan = focus_candidates_after_remove(&entry.old_run_ids, &run_id, new_run_ids);
                actions.push(QueueEditAction::MoveFocusAfterRemove { run_id, plan });
            }
        }
        actions
    }

    fn reconcile_edit_with_queue(
        &mut self,
        key: &ThreadTextKey,
        present: &BTreeSet<&str>,
        saved_unsent: &str,
    ) -> Vec<QueueEditAction> {
        match &mut self.phase {
            EditPhase::Idle => Vec::new(),
            EditPhase::Updating(updating) => {
                if updating.edit.key == *key && !present.contains(updating.edit.run_id.as_str()) {
                    updating.left_queue = true;
                }
                Vec::new()
            }
            EditPhase::Editing(edit) => {
                if edit.key != *key || present.contains(edit.run_id.as_str()) {
                    return Vec::new();
                }
                let EditPhase::Editing(edit) = std::mem::replace(&mut self.phase, EditPhase::Idle)
                else {
                    return Vec::new();
                };
                self.notice = None;
                finish_with_b50(edit, false, saved_unsent)
            }
        }
    }
}

fn finish_with_b50(
    edit: ActiveEdit,
    update_succeeded: bool,
    saved_unsent: &str,
) -> Vec<QueueEditAction> {
    let outcome = resolve_b50(
        update_succeeded,
        &edit.original_text,
        &edit.draft_text,
        saved_unsent,
    );
    match outcome {
        B50Outcome::UpdateSucceeded | B50Outcome::TextUnchanged => {
            vec![QueueEditAction::RestoreSavedUnsent {
                key: edit.key,
                focus: true,
            }]
        }
        B50Outcome::MovedToComposer => vec![
            QueueEditAction::SetComposerText {
                key: edit.key,
                text: edit.draft_text,
                persist_unsent: true,
                focus: true,
            },
            QueueEditAction::PushTimedNotice {
                id: queue_texts::B50_MOVED_NOTICE_ID.to_string(),
                kind: NoticeKind::Info,
                text: queue_texts::B50_MOVED_NOTICE_TEXT.to_string(),
                reason: None,
            },
        ],
        B50Outcome::Dropped => vec![
            QueueEditAction::RestoreSavedUnsent {
                key: edit.key,
                focus: true,
            },
            QueueEditAction::PushTimedNotice {
                id: queue_texts::B50_DROPPED_NOTICE_ID.to_string(),
                kind: NoticeKind::Warning,
                text: queue_texts::B50_DROPPED_NOTICE_TEXT.to_string(),
                reason: None,
            },
        ],
    }
}

fn reuse_lost_command_id(lost: Option<&LostEditAttempt>, submitted_text: &str) -> Option<String> {
    lost.filter(|attempt| attempt.submitted_text == submitted_text)
        .map(|attempt| attempt.command_id.clone())
}

fn non_empty_reason(reason: &str) -> Option<String> {
    let trimmed = reason.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn build_standing_notice(thread_id: &str, run_id: &str, reason: &str) -> QueueEditNotice {
    let safe_reason = control_pictures(reason);
    let text = queue_texts::edit_refused_text(&safe_reason);
    let display = queue_texts::one_line_display(&text);
    QueueEditNotice {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        reason: non_empty_reason(&safe_reason),
        text,
        display,
    }
}

#[cfg(test)]
#[path = "queue_edit_model_tests.rs"]
mod tests;
