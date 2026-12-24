//! Pure discard and undo model for sidebar drafts and thread unsent text.
//! Spec 09 B70 to B72, A36, A39, spec 14 B161, B166 and spec 08 B38.

use std::collections::BTreeSet;
use std::fmt;

use crate::local_state::{
    Draft, LocalState, SavedThreadTexts, ThreadTextKey, debug_text_len, remove_draft,
};
use crate::saved_text::set_thread_text_owned;

pub const DISCARD_UNDO_DURATION_MS: i64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiscardTarget {
    Draft {
        environment_id: String,
        draft_id: String,
    },
    Thread {
        key: ThreadTextKey,
    },
}

impl DiscardTarget {
    pub fn environment_id(&self) -> &str {
        match self {
            Self::Draft { environment_id, .. } => environment_id,
            Self::Thread { key } => &key.environment_id,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum DiscardedItem {
    Draft(Draft),
    Thread { key: ThreadTextKey, text: String },
}

impl DiscardedItem {
    pub fn target(&self) -> DiscardTarget {
        match self {
            Self::Draft(draft) => DiscardTarget::Draft {
                environment_id: draft.environment_id.clone(),
                draft_id: draft.draft_id.clone(),
            },
            Self::Thread { key, .. } => DiscardTarget::Thread { key: key.clone() },
        }
    }
}

impl fmt::Debug for DiscardedItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Draft(draft) => formatter
                .debug_tuple("DiscardedItem::Draft")
                .field(draft)
                .finish(),
            Self::Thread { key, text } => formatter
                .debug_struct("DiscardedItem::Thread")
                .field("key", key)
                .field("text_len", &debug_text_len(text))
                .finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscardUndoState {
    entries: Vec<DiscardedItem>,
    expires_at_ms: Option<i64>,
}

impl DiscardUndoState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn count(&self) -> usize {
        self.entries.len()
    }

    pub fn expires_at_ms(&self) -> Option<i64> {
        self.expires_at_ms
    }

    pub fn remaining_ms(&self, now_ms: i64) -> Option<i64> {
        let expires_at = self.expires_at_ms?;
        if self.entries.is_empty() {
            return None;
        }
        Some(expires_at.saturating_sub(now_ms).max(0))
    }

    fn with_item(mut self, item: DiscardedItem, now_ms: i64) -> Self {
        let target = item.target();
        self.entries.retain(|existing| existing.target() != target);
        self.entries.push(item);
        self.expires_at_ms = Some(now_ms.saturating_add(DISCARD_UNDO_DURATION_MS));
        self
    }

    fn retain_items(mut self, keep: impl Fn(&DiscardedItem) -> bool) -> Self {
        self.entries.retain(keep);
        if self.entries.is_empty() {
            self.expires_at_ms = None;
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscardOutcome {
    pub state: LocalState,
    pub undo: DiscardUndoState,
    pub discarded: bool,
    pub open_draft_discarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoConflict {
    pub target: DiscardTarget,
}

#[derive(Clone, PartialEq, Eq)]
pub struct UndoOutcome {
    pub state: LocalState,
    pub undo: DiscardUndoState,
    pub restored_draft_ids: Vec<String>,
    pub restored_thread_texts: Vec<(ThreadTextKey, String)>,
    pub conflicts: Vec<UndoConflict>,
}

impl fmt::Debug for UndoOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let thread_lens: Vec<(&ThreadTextKey, usize)> = self
            .restored_thread_texts
            .iter()
            .map(|(key, text)| (key, debug_text_len(text)))
            .collect();
        formatter
            .debug_struct("UndoOutcome")
            .field("state", &self.state)
            .field("undo", &self.undo)
            .field("restored_draft_ids", &self.restored_draft_ids)
            .field("restored_thread_text_lens", &thread_lens)
            .field("conflicts", &self.conflicts)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarFocusAfterDiscard {
    Row(String),
    UndoControl,
}

pub fn has_nonblank_text(text: &str) -> bool {
    text.chars().any(|character| !character.is_whitespace())
}

pub fn thread_has_draft_mark(
    thread_texts: &SavedThreadTexts,
    key: &ThreadTextKey,
    is_open: bool,
) -> bool {
    if is_open {
        return false;
    }
    thread_texts.unsent_text(key).is_some_and(has_nonblank_text)
}

pub fn thread_can_discard_text(has_draft_mark: bool, is_sending: bool) -> bool {
    has_draft_mark && !is_sending
}

pub fn expire_undo(undo: DiscardUndoState, now_ms: i64) -> DiscardUndoState {
    match undo.expires_at_ms {
        Some(expires_at) if now_ms >= expires_at => DiscardUndoState::new(),
        Some(_) if undo.entries.is_empty() => DiscardUndoState::new(),
        _ => undo,
    }
}

pub fn discard_draft(
    state: LocalState,
    undo: DiscardUndoState,
    draft_id: &str,
    open_draft_id: Option<&str>,
    is_sending: bool,
    now_ms: i64,
) -> DiscardOutcome {
    let undo = expire_undo(undo, now_ms);
    let Some(draft) = state.drafts.get(draft_id).cloned() else {
        return unchanged_discard(state, undo);
    };
    if draft.is_promoting() || is_sending {
        return unchanged_discard(state, undo);
    }
    let is_open = open_draft_id == Some(draft_id);
    if !draft.has_nonblank_text() && !is_open {
        return unchanged_discard(state, undo);
    }
    let next_state = remove_draft(state, draft_id);
    let next_undo = if draft.has_nonblank_text() {
        undo.with_item(DiscardedItem::Draft(clean_draft_snapshot(draft)), now_ms)
    } else {
        undo
    };
    DiscardOutcome {
        state: next_state,
        undo: next_undo,
        discarded: true,
        open_draft_discarded: is_open,
    }
}

pub fn discard_thread_text(
    state: LocalState,
    undo: DiscardUndoState,
    key: &ThreadTextKey,
    open_thread: Option<&ThreadTextKey>,
    is_sending: bool,
    now_ms: i64,
) -> DiscardOutcome {
    let undo = expire_undo(undo, now_ms);
    if open_thread == Some(key) || is_sending {
        return unchanged_discard(state, undo);
    }
    let Some(text) = state
        .thread_texts
        .unsent_text(key)
        .filter(|text| has_nonblank_text(text))
        .map(str::to_string)
    else {
        return unchanged_discard(state, undo);
    };
    let next_state = set_thread_text_owned(state, key, String::new());
    let next_undo = undo.with_item(
        DiscardedItem::Thread {
            key: key.clone(),
            text,
        },
        now_ms,
    );
    DiscardOutcome {
        state: next_state,
        undo: next_undo,
        discarded: true,
        open_draft_discarded: false,
    }
}

pub fn apply_undo(state: LocalState, undo: DiscardUndoState, now_ms: i64) -> UndoOutcome {
    let undo = expire_undo(undo, now_ms);
    let mut next_state = state;
    let mut restored_draft_ids = Vec::new();
    let mut restored_thread_texts = Vec::new();
    let mut conflicts = Vec::new();
    for item in undo.entries {
        match item {
            DiscardedItem::Draft(draft) => {
                apply_draft_undo(
                    &mut next_state,
                    draft,
                    &mut restored_draft_ids,
                    &mut conflicts,
                );
            }
            DiscardedItem::Thread { key, text } => {
                apply_thread_undo(
                    &mut next_state,
                    key,
                    text,
                    &mut restored_thread_texts,
                    &mut conflicts,
                );
            }
        }
    }
    UndoOutcome {
        state: next_state,
        undo: DiscardUndoState::new(),
        restored_draft_ids,
        restored_thread_texts,
        conflicts,
    }
}

pub fn prune_on_send(undo: DiscardUndoState, target: &DiscardTarget) -> DiscardUndoState {
    undo.retain_items(|item| item.target() != *target)
}

pub fn prune_deleted_thread(undo: DiscardUndoState, key: &ThreadTextKey) -> DiscardUndoState {
    undo.retain_items(
        |item| !matches!(item, DiscardedItem::Thread { key: item_key, .. } if item_key == key),
    )
}

pub fn prune_missing_threads(
    undo: DiscardUndoState,
    environment_id: &str,
    live_thread_ids: &BTreeSet<String>,
) -> DiscardUndoState {
    undo.retain_items(|item| match item {
        DiscardedItem::Thread { key, .. } if key.environment_id == environment_id => {
            live_thread_ids.contains(&key.thread_id)
        }
        _ => true,
    })
}

pub fn prune_environment(undo: DiscardUndoState, environment_id: &str) -> DiscardUndoState {
    undo.retain_items(|item| item.target().environment_id() != environment_id)
}

pub fn focus_after_discard(
    row_keys_before: &[String],
    discarded_row_key: &str,
    row_removed: bool,
) -> SidebarFocusAfterDiscard {
    if !row_removed {
        return SidebarFocusAfterDiscard::Row(discarded_row_key.to_string());
    }
    let Some(index) = row_keys_before
        .iter()
        .position(|key| key == discarded_row_key)
    else {
        return SidebarFocusAfterDiscard::UndoControl;
    };
    if let Some(next_key) = row_keys_before.get(index + 1) {
        return SidebarFocusAfterDiscard::Row(next_key.clone());
    }
    if let Some(prev_index) = index.checked_sub(1)
        && let Some(prev_key) = row_keys_before.get(prev_index)
    {
        return SidebarFocusAfterDiscard::Row(prev_key.clone());
    }
    SidebarFocusAfterDiscard::UndoControl
}

fn unchanged_discard(state: LocalState, undo: DiscardUndoState) -> DiscardOutcome {
    DiscardOutcome {
        state,
        undo,
        discarded: false,
        open_draft_discarded: false,
    }
}

fn clean_draft_snapshot(mut draft: Draft) -> Draft {
    draft.promotion_target = None;
    draft.first_message_id = None;
    draft.promotion_started_this_run = false;
    draft
}

fn apply_draft_undo(
    state: &mut LocalState,
    draft: Draft,
    restored_draft_ids: &mut Vec<String>,
    conflicts: &mut Vec<UndoConflict>,
) {
    let has_conflict = state
        .drafts
        .get(&draft.draft_id)
        .is_some_and(|existing| existing.is_promoting() || existing.has_nonblank_text());
    if has_conflict {
        conflicts.push(UndoConflict {
            target: DiscardTarget::Draft {
                environment_id: draft.environment_id,
                draft_id: draft.draft_id,
            },
        });
        return;
    }
    let id = draft.draft_id.clone();
    state.drafts.insert(id.clone(), clean_draft_snapshot(draft));
    restored_draft_ids.push(id);
}

fn apply_thread_undo(
    state: &mut LocalState,
    key: ThreadTextKey,
    text: String,
    restored_thread_texts: &mut Vec<(ThreadTextKey, String)>,
    conflicts: &mut Vec<UndoConflict>,
) {
    if state
        .thread_texts
        .unsent_text(&key)
        .is_some_and(has_nonblank_text)
    {
        conflicts.push(UndoConflict {
            target: DiscardTarget::Thread { key },
        });
        return;
    }
    let current = std::mem::take(state);
    *state = set_thread_text_owned(current, &key, text.clone());
    restored_thread_texts.push((key, text));
}

#[cfg(test)]
#[path = "sidebar_discard_model_tests.rs"]
mod tests;
