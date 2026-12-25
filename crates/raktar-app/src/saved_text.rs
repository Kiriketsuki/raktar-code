//! Saved unsent and sent text of a started thread. Spec 14 B166 to B168.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::local_state::{
    Draft, LocalState, PromotionTarget, SavedThreadTexts, ThreadTextEntry, ThreadTextKey,
    debug_text_len, drafts_for_storage, link_draft_for_send,
};
use crate::storage::{LocalStateStore, StorageError};

/// A result of the saved text rule for the composer or a notice.
#[derive(Clone, PartialEq, Eq)]
pub enum SavedTextEffect {
    PutInComposer {
        key: ThreadTextKey,
        text: String,
    },
    OfferInNotice {
        key: ThreadTextKey,
        message_id: String,
        text: String,
    },
}

impl fmt::Debug for SavedTextEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PutInComposer { key, text } => formatter
                .debug_struct("SavedTextEffect::PutInComposer")
                .field("key", key)
                .field("text_len", &debug_text_len(text))
                .finish(),
            Self::OfferInNotice {
                key,
                message_id,
                text,
            } => formatter
                .debug_struct("SavedTextEffect::OfferInNotice")
                .field("key", key)
                .field("message_id", message_id)
                .field("text_len", &debug_text_len(text))
                .finish(),
        }
    }
}

/// Facts of the live data for one environment.
///
/// `message_ids` holds one entry for each loaded thread.
/// A message in the queue of a run counts as held.
/// A thread absent from the catalog is not the same as a deleted thread.
/// `unknown_thread_ids` holds threads for which the server said it does not know them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveDataFacts {
    pub environment_id: String,
    pub is_live: bool,
    pub held_thread_ids: BTreeSet<String>,
    pub deleted_thread_ids: BTreeSet<String>,
    pub unknown_thread_ids: BTreeSet<String>,
    pub message_ids: BTreeMap<String, BTreeSet<String>>,
}

impl LiveDataFacts {
    pub fn not_live(environment_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            is_live: false,
            ..Self::default()
        }
    }

    pub fn live(environment_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            is_live: true,
            ..Self::default()
        }
    }

    pub fn with_held_threads(mut self, thread_ids: impl IntoIterator<Item = String>) -> Self {
        self.held_thread_ids = thread_ids.into_iter().collect();
        self
    }

    pub fn with_deleted_threads(mut self, thread_ids: impl IntoIterator<Item = String>) -> Self {
        self.deleted_thread_ids = thread_ids.into_iter().collect();
        self
    }

    pub fn with_unknown_threads(mut self, thread_ids: impl IntoIterator<Item = String>) -> Self {
        self.unknown_thread_ids = thread_ids.into_iter().collect();
        self
    }

    /// Add a loaded thread and the message ids it holds. A queued message counts as held.
    pub fn with_thread_messages(
        mut self,
        thread_id: impl Into<String>,
        message_ids: impl IntoIterator<Item = String>,
    ) -> Self {
        self.message_ids
            .insert(thread_id.into(), message_ids.into_iter().collect());
        self
    }
}

/// One save before a send command goes out. Spec 14 B167.
#[derive(Clone, PartialEq, Eq)]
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

impl fmt::Debug for SendSave {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thread {
                key,
                message_id,
                text,
            } => formatter
                .debug_struct("SendSave::Thread")
                .field("key", key)
                .field("message_id", message_id)
                .field("text_len", &debug_text_len(text))
                .finish(),
            Self::Draft {
                draft_id,
                target,
                message_id,
            } => formatter
                .debug_struct("SendSave::Draft")
                .field("draft_id", draft_id)
                .field("target", target)
                .field("message_id", message_id)
                .finish(),
        }
    }
}

/// Error from the save before a send command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveBeforeSendError {
    DraftNotFound,
    WriterStopped,
    Storage(StorageError),
}

impl SaveBeforeSendError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::DraftNotFound => "draft-not-found",
            Self::WriterStopped => "save-writer-stopped",
            Self::Storage(error) => error.kind().as_str(),
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::DraftNotFound => "the draft for the first send was not found",
            Self::WriterStopped => "the state writer is not running",
            Self::Storage(error) => error.message(),
        }
    }
}

impl fmt::Display for SaveBeforeSendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.tag(), self.message())
    }
}

impl std::error::Error for SaveBeforeSendError {}

impl From<StorageError> for SaveBeforeSendError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

/// Save the text and chosen id on disk before the send command leaves the app.
pub fn save_before_send<S: LocalStateStore + ?Sized>(
    store: &S,
    state: &LocalState,
    save: SendSave,
) -> Result<LocalState, SaveBeforeSendError> {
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
            if !state.drafts.contains_key(&draft_id) {
                return Err(SaveBeforeSendError::DraftNotFound);
            }
            let next = link_draft_for_send(state.clone(), &draft_id, target, &message_id);
            let kept = drafts_for_storage(&next.drafts);
            store.save_drafts(&kept)?;
            Ok(next)
        }
    }
}

/// Save or clear the unsent text of the composer for one started thread.
pub fn set_thread_text(state: LocalState, key: &ThreadTextKey, text: &str) -> LocalState {
    set_thread_text_owned(state, key, text.to_string())
}

pub fn set_thread_text_owned(
    mut state: LocalState,
    key: &ThreadTextKey,
    text: String,
) -> LocalState {
    if text.is_empty() {
        if let Some(threads) = state.thread_texts.environments.get_mut(&key.environment_id)
            && let Some(entries) = threads.get_mut(&key.thread_id)
        {
            entries.retain(|entry| entry.message_id.is_some());
            if entries.is_empty() {
                threads.remove(&key.thread_id);
            }
            if threads.is_empty() {
                state.thread_texts.environments.remove(&key.environment_id);
            }
        }
        return state;
    }
    let threads = state
        .thread_texts
        .environments
        .entry(key.environment_id.clone())
        .or_default();
    let entries = threads.entry(key.thread_id.clone()).or_default();
    if let Some(entry) = entries.iter_mut().find(|entry| entry.message_id.is_none()) {
        entry.text = text;
        entry.notice_offered = false;
    } else {
        entries.push(unsent_entry(text));
    }
    state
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
    remove_key(&mut next.thread_texts, key);
    next
}

/// Delete the saved drafts and thread texts of one environment. Spec 14 B118 and B161.
pub fn delete_environment_saved_data(state: LocalState, environment_id: &str) -> LocalState {
    let mut next = state;
    next.drafts
        .retain(|_draft_id, draft| draft.environment_id != environment_id);
    next.thread_texts.environments.remove(environment_id);
    next
}

/// Apply a send failure before server acceptance. Spec 10 B25, E8 and spec 14 B167.
pub fn fail_send(
    state: LocalState,
    key: &ThreadTextKey,
    message_id: &str,
) -> (LocalState, Option<SavedTextEffect>) {
    let composer_is_empty = state.thread_texts.unsent_text(key).is_none();
    let Some(text) = state
        .thread_texts
        .send_copy(key, message_id)
        .map(str::to_string)
    else {
        return (state, None);
    };
    if !composer_is_empty {
        let mut next = state;
        mark_notice_offered(&mut next.thread_texts, key, message_id);
        let effect = SavedTextEffect::OfferInNotice {
            key: key.clone(),
            message_id: message_id.to_string(),
            text,
        };
        return (next, Some(effect));
    }
    let next = without_send_copy(state, key, message_id);
    let next = set_thread_text(next, key, &text);
    let effect = SavedTextEffect::PutInComposer {
        key: key.clone(),
        text,
    };
    (next, Some(effect))
}

/// Resolve saved copies and promoting drafts when live facts for one environment arrive.
///
/// The caller gives facts for one environment.
/// The message map has one entry for each loaded thread.
/// A queued message of a run counts in that thread set.
/// A copy waits while its thread is not deleted and its messages are not loaded.
/// An unknown thread from the server restores its draft or copy under B168.
/// A deleted thread drops its saved texts.
/// The rule changes only records of the environment in the facts.
/// The rule touches only copies and drafts loaded from disk at the start of the app.
/// The runtime marks keep sends of this run unchanged.
/// A copy offered in a notice gets `notice_offered` true and no second offer in this run.
/// The caller reads each result once, in order.
pub fn resolve_saved_text_on_start(
    state: LocalState,
    facts: &LiveDataFacts,
) -> (LocalState, Vec<SavedTextEffect>) {
    if !facts.is_live {
        return (state, Vec::new());
    }
    let mut next = state;
    let mut effects = Vec::new();
    restore_promoting_drafts(&mut next.drafts, facts);
    for key in collect_thread_keys(&next.thread_texts, &facts.environment_id) {
        resolve_thread(&mut next.thread_texts, &key, facts, &mut effects);
    }
    (next, effects)
}

fn restore_promoting_drafts(drafts: &mut BTreeMap<String, Draft>, facts: &LiveDataFacts) {
    let mut remove_ids = Vec::new();
    for (draft_id, draft) in drafts.iter_mut() {
        if draft.environment_id != facts.environment_id || draft.promotion_started_this_run {
            continue;
        }
        let Some(thread_id) = draft
            .promotion_target
            .as_ref()
            .map(|target| target.thread_id.clone())
        else {
            continue;
        };
        if facts.held_thread_ids.contains(&thread_id)
            || facts.deleted_thread_ids.contains(&thread_id)
        {
            remove_ids.push(draft_id.clone());
        } else if facts.unknown_thread_ids.contains(&thread_id) {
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
    facts: &LiveDataFacts,
    effects: &mut Vec<SavedTextEffect>,
) {
    let deleted = facts.deleted_thread_ids.contains(&key.thread_id);
    let original = entries_for(texts, key);
    let loaded = facts.message_ids.get(&key.thread_id);
    let unknown = facts.unknown_thread_ids.contains(&key.thread_id);
    let mut has_unsent = !deleted && original.iter().any(|entry| entry.message_id.is_none());
    let mut rebuilt = Vec::with_capacity(original.len());
    for entry in original {
        if entry.sent_this_run {
            rebuilt.push(entry);
            continue;
        }
        if deleted {
            continue;
        }
        if let Some(entry) = resolve_copy(entry, key, loaded, unknown, has_unsent, effects) {
            has_unsent = has_unsent || entry.message_id.is_none();
            rebuilt.push(entry);
        }
    }
    store_entries(texts, key, rebuilt);
}

fn resolve_copy(
    entry: ThreadTextEntry,
    key: &ThreadTextKey,
    loaded: Option<&BTreeSet<String>>,
    thread_unknown: bool,
    has_unsent: bool,
    effects: &mut Vec<SavedTextEffect>,
) -> Option<ThreadTextEntry> {
    let ThreadTextEntry {
        text,
        message_id,
        notice_offered,
        ..
    } = entry;
    let Some(message_id) = message_id else {
        return Some(unsent_entry(text));
    };
    if !thread_unknown {
        let Some(loaded_ids) = loaded else {
            return Some(copy_entry(text, message_id, notice_offered));
        };
        if loaded_ids.contains(&message_id) {
            return None;
        }
    }
    if notice_offered {
        return Some(copy_entry(text, message_id, true));
    }
    Some(resolve_unaccepted_copy(
        text, message_id, key, has_unsent, effects,
    ))
}

fn resolve_unaccepted_copy(
    text: String,
    message_id: String,
    key: &ThreadTextKey,
    has_unsent: bool,
    effects: &mut Vec<SavedTextEffect>,
) -> ThreadTextEntry {
    if has_unsent {
        effects.push(SavedTextEffect::OfferInNotice {
            key: key.clone(),
            message_id: message_id.clone(),
            text: text.clone(),
        });
        return copy_entry(text, message_id, true);
    }
    effects.push(SavedTextEffect::PutInComposer {
        key: key.clone(),
        text: text.clone(),
    });
    unsent_entry(text)
}

fn copy_entry(text: String, message_id: String, notice_offered: bool) -> ThreadTextEntry {
    ThreadTextEntry {
        text,
        message_id: Some(message_id),
        notice_offered,
        sent_this_run: false,
    }
}

fn unsent_entry(text: String) -> ThreadTextEntry {
    ThreadTextEntry {
        text,
        message_id: None,
        notice_offered: false,
        sent_this_run: false,
    }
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

fn mark_notice_offered(texts: &mut SavedThreadTexts, key: &ThreadTextKey, message_id: &str) {
    let mut entries = entries_for(texts, key);
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| entry.message_id.as_deref() == Some(message_id))
    {
        entry.notice_offered = true;
    }
    store_entries(texts, key, entries);
}

fn entries_for(texts: &SavedThreadTexts, key: &ThreadTextKey) -> Vec<ThreadTextEntry> {
    texts.entries(key).to_vec()
}

fn upsert_send_copy(entries: &mut Vec<ThreadTextEntry>, message_id: &str, text: &str) {
    let existing = entries
        .iter()
        .position(|entry| entry.message_id.as_deref() == Some(message_id));
    if let Some(entry) = existing.and_then(|index| entries.get_mut(index)) {
        entry.text = text.to_string();
        entry.notice_offered = false;
        entry.sent_this_run = true;
        return;
    }
    entries.push(ThreadTextEntry {
        text: text.to_string(),
        message_id: Some(message_id.to_string()),
        notice_offered: false,
        sent_this_run: true,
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

fn collect_thread_keys(texts: &SavedThreadTexts, environment_id: &str) -> Vec<ThreadTextKey> {
    let Some(threads) = texts.environments.get(environment_id) else {
        return Vec::new();
    };
    threads
        .keys()
        .map(|thread_id| ThreadTextKey::new(environment_id, thread_id.clone()))
        .collect()
}
