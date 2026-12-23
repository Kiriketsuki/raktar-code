//! Saved unsent and sent text of a started thread. Spec 14 B166 to B168.

use std::collections::{BTreeMap, BTreeSet};

use crate::local_state::{
    Draft, LocalState, PromotionTarget, SavedThreadTexts, ThreadTextEntry, ThreadTextKey,
    link_draft_for_send,
};
use crate::storage::{LocalStateStore, StorageError};

/// A result of the saved text rule for the composer or a notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedTextEffect {
    PutInComposer { key: ThreadTextKey, text: String },
    OfferInNotice { key: ThreadTextKey, text: String },
}

/// Facts of the live data that the server holds for one environment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveDataFacts {
    pub is_live: bool,
    pub thread_ids: BTreeSet<String>,
    pub message_ids: BTreeSet<String>,
}

impl LiveDataFacts {
    pub fn not_live() -> Self {
        Self::default()
    }

    pub fn live(
        thread_ids: impl IntoIterator<Item = String>,
        message_ids: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            is_live: true,
            thread_ids: thread_ids.into_iter().collect(),
            message_ids: message_ids.into_iter().collect(),
        }
    }
}

/// One save before a send command goes out. Spec 14 B167.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendSave {
    Thread {
        key: ThreadTextKey,
        message_id: String,
        text: String,
    },
    Draft {
        draft_id: String,
        target: PromotionTarget,
        message_id: String,
    },
}

/// Save the text and chosen id on disk before the send command leaves the app.
pub fn save_before_send<S: LocalStateStore + ?Sized>(
    store: &S,
    state: &LocalState,
    save: SendSave,
) -> Result<LocalState, StorageError> {
    match save {
        SendSave::Thread {
            key,
            message_id,
            text,
        } => {
            let next = record_send_copy(state.clone(), &key, &message_id, &text);
            store.save_thread_texts(&next.thread_texts)?;
            Ok(next)
        }
        SendSave::Draft {
            draft_id,
            target,
            message_id,
        } => {
            let next = link_draft_for_send(state.clone(), &draft_id, target, &message_id);
            store.save_drafts(&next.drafts)?;
            Ok(next)
        }
    }
}

/// Save or clear the unsent text of the composer for one started thread.
pub fn set_thread_text(state: LocalState, key: &ThreadTextKey, text: &str) -> LocalState {
    let mut next = state;
    let mut entries = entries_for(&next.thread_texts, key);
    if text.is_empty() {
        entries.retain(|entry| entry.message_id.is_some());
    } else if !update_unsent_text(&mut entries, text) {
        entries.push(ThreadTextEntry {
            text: text.to_string(),
            message_id: None,
        });
    }
    store_entries(&mut next.thread_texts, key, entries);
    next
}

pub fn clear_thread_text(state: LocalState, key: &ThreadTextKey) -> LocalState {
    set_thread_text(state, key, "")
}

/// Record a send copy with its message id and clear the composer text of the thread.
pub fn record_send_copy(
    state: LocalState,
    key: &ThreadTextKey,
    message_id: &str,
    text: &str,
) -> LocalState {
    let mut next = state;
    let mut entries = entries_for(&next.thread_texts, key);
    entries.retain(|entry| entry.message_id.is_some());
    upsert_send_copy(&mut entries, message_id, text);
    store_entries(&mut next.thread_texts, key, entries);
    next
}

pub fn accept_send_copy(state: LocalState, key: &ThreadTextKey, message_id: &str) -> LocalState {
    without_send_copy(state, key, message_id)
}

pub fn dismiss_send_copy(state: LocalState, key: &ThreadTextKey, message_id: &str) -> LocalState {
    without_send_copy(state, key, message_id)
}

pub fn delete_thread_texts(state: LocalState, key: &ThreadTextKey) -> LocalState {
    let mut next = state;
    let remove_environment = match next.thread_texts.environments.get_mut(&key.environment_id) {
        Some(threads) => {
            threads.remove(&key.thread_id);
            threads.is_empty()
        }
        None => false,
    };
    if remove_environment {
        next.thread_texts.environments.remove(&key.environment_id);
    }
    next
}

/// Apply a send failure before server acceptance. Spec 10 B25, E8 and spec 14 B167.
pub fn fail_send(
    state: LocalState,
    key: &ThreadTextKey,
    message_id: &str,
    composer_is_empty: bool,
) -> (LocalState, Option<SavedTextEffect>) {
    let Some(text) = state
        .thread_texts
        .send_copy(key, message_id)
        .map(str::to_string)
    else {
        return (state, None);
    };
    if !composer_is_empty {
        let effect = SavedTextEffect::OfferInNotice {
            key: key.clone(),
            text,
        };
        return (state, Some(effect));
    }
    let next = without_send_copy(state, key, message_id);
    let next = set_thread_text(next, key, &text);
    let effect = SavedTextEffect::PutInComposer {
        key: key.clone(),
        text,
    };
    (next, Some(effect))
}

/// Rule at the start of the app. It waits for live data and resolves copies and promoting drafts.
pub fn resolve_saved_text_on_start(
    state: LocalState,
    live: &LiveDataFacts,
) -> (LocalState, Vec<SavedTextEffect>) {
    if !live.is_live {
        return (state, Vec::new());
    }
    let mut next = state;
    let mut effects = Vec::new();
    restore_promoting_drafts(&mut next.drafts, live);
    for key in collect_thread_keys(&next.thread_texts) {
        resolve_thread(&mut next.thread_texts, &key, live, &mut effects);
    }
    (next, effects)
}

fn restore_promoting_drafts(drafts: &mut BTreeMap<String, Draft>, live: &LiveDataFacts) {
    let mut remove_ids = Vec::new();
    for (draft_id, draft) in drafts.iter_mut() {
        let Some(thread_id) = draft
            .promotion_target
            .as_ref()
            .map(|target| target.thread_id.clone())
        else {
            continue;
        };
        if live.thread_ids.contains(&thread_id) {
            remove_ids.push(draft_id.clone());
        } else {
            draft.promotion_target = None;
            draft.first_message_id = None;
            if !draft.should_keep() {
                remove_ids.push(draft_id.clone());
            }
        }
    }
    for draft_id in remove_ids {
        drafts.remove(&draft_id);
    }
}

fn resolve_thread(
    texts: &mut SavedThreadTexts,
    key: &ThreadTextKey,
    live: &LiveDataFacts,
    effects: &mut Vec<SavedTextEffect>,
) {
    let original = entries_for(texts, key);
    let mut has_unsent = original.iter().any(|entry| entry.message_id.is_none());
    let mut rebuilt = Vec::with_capacity(original.len());
    for entry in original {
        let ThreadTextEntry { text, message_id } = entry;
        match message_id {
            None => rebuilt.push(ThreadTextEntry {
                text,
                message_id: None,
            }),
            Some(message_id) if live.message_ids.contains(&message_id) => {}
            Some(message_id) if has_unsent => {
                effects.push(SavedTextEffect::OfferInNotice {
                    key: key.clone(),
                    text: text.clone(),
                });
                rebuilt.push(ThreadTextEntry {
                    text,
                    message_id: Some(message_id),
                });
            }
            Some(_) => {
                effects.push(SavedTextEffect::PutInComposer {
                    key: key.clone(),
                    text: text.clone(),
                });
                rebuilt.push(ThreadTextEntry {
                    text,
                    message_id: None,
                });
                has_unsent = true;
            }
        }
    }
    store_entries(texts, key, rebuilt);
}

fn without_send_copy(state: LocalState, key: &ThreadTextKey, message_id: &str) -> LocalState {
    let mut next = state;
    let entries: Vec<ThreadTextEntry> = entries_for(&next.thread_texts, key)
        .into_iter()
        .filter(|entry| entry.message_id.as_deref() != Some(message_id))
        .collect();
    store_entries(&mut next.thread_texts, key, entries);
    next
}

fn entries_for(texts: &SavedThreadTexts, key: &ThreadTextKey) -> Vec<ThreadTextEntry> {
    texts.entries(key).to_vec()
}

fn update_unsent_text(entries: &mut [ThreadTextEntry], text: &str) -> bool {
    if let Some(entry) = entries.iter_mut().find(|entry| entry.message_id.is_none()) {
        entry.text = text.to_string();
        return true;
    }
    false
}

fn upsert_send_copy(entries: &mut Vec<ThreadTextEntry>, message_id: &str, text: &str) {
    let existing = entries
        .iter()
        .position(|entry| entry.message_id.as_deref() == Some(message_id));
    if let Some(entry) = existing.and_then(|index| entries.get_mut(index)) {
        entry.text = text.to_string();
        return;
    }
    entries.push(ThreadTextEntry {
        text: text.to_string(),
        message_id: Some(message_id.to_string()),
    });
}

fn store_entries(texts: &mut SavedThreadTexts, key: &ThreadTextKey, entries: Vec<ThreadTextEntry>) {
    if entries.is_empty() {
        remove_key(texts, key);
        return;
    }
    texts
        .environments
        .entry(key.environment_id.clone())
        .or_default()
        .insert(key.thread_id.clone(), entries);
}

fn remove_key(texts: &mut SavedThreadTexts, key: &ThreadTextKey) {
    let remove_environment = match texts.environments.get_mut(&key.environment_id) {
        Some(threads) => {
            threads.remove(&key.thread_id);
            threads.is_empty()
        }
        None => false,
    };
    if remove_environment {
        texts.environments.remove(&key.environment_id);
    }
}

fn collect_thread_keys(texts: &SavedThreadTexts) -> Vec<ThreadTextKey> {
    let mut keys = Vec::new();
    for (environment_id, threads) in &texts.environments {
        for thread_id in threads.keys() {
            keys.push(ThreadTextKey::new(
                environment_id.clone(),
                thread_id.clone(),
            ));
        }
    }
    keys
}
