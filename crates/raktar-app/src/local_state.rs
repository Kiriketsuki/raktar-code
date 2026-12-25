use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::client_ids::IdError;
use crate::model_choice::LastModelChoice;

pub const SIDEBAR_WRITE_DELAY_MS: i64 = 500;
pub const DRAFT_WRITE_DELAY_MS: i64 = 300;
pub const THREAD_TEXT_WRITE_DELAY_MS: i64 = 300;
pub const LAST_CHOICE_WRITE_DELAY_MS: i64 = 300;
pub const LOCAL_STATE_RETRY_DELAY_MS: i64 = 500;
pub const LOCAL_STATE_SLOW_RETRY_DELAY_MS: i64 = 30_000;
pub const LOCAL_STATE_RETRY_LIMIT: u8 = 3;
pub const LOCAL_STATE_WRITE_FAILED_NOTICE_ID: &str = "local-state-write-failed";
pub const LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT: &str =
    "Local state could not be saved yet. Your changes stay in memory while the app keeps trying.";
pub const DEFAULT_PROJECT_EXPANDED: bool = true;
pub const DEFAULT_SIDEBAR_OPEN: bool = true;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarState {
    pub expanded_projects: BTreeMap<String, bool>,
    pub project_order: Vec<String>,
    pub last_visit_times: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_open: Option<bool>,
}

impl SidebarState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_project_expanded(&self, project_id: &str) -> bool {
        match self.expanded_projects.get(project_id) {
            Some(expanded) => *expanded,
            None => DEFAULT_PROJECT_EXPANDED,
        }
    }

    pub fn set_project_expanded(mut self, project_id: &str, expanded: bool) -> Self {
        self.expanded_projects
            .insert(project_id.to_string(), expanded);
        self
    }

    pub fn set_project_order(mut self, project_order: Vec<String>) -> Self {
        self.project_order = project_order;
        self
    }

    pub fn record_thread_visit(mut self, thread_id: &str, visited_at_ms: i64) -> Self {
        self.last_visit_times
            .insert(thread_id.to_string(), visited_at_ms);
        self
    }

    pub fn is_sidebar_open(&self) -> bool {
        self.sidebar_open.unwrap_or(DEFAULT_SIDEBAR_OPEN)
    }

    pub fn set_sidebar_open(mut self, open: bool) -> Self {
        self.sidebar_open = Some(open);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromotionTarget {
    pub environment_id: String,
    pub thread_id: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub draft_id: String,
    pub environment_id: String,
    pub project_id: String,
    pub created_at_ms: i64,
    pub text: String,
    #[serde(default)]
    pub configured_provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub promotion_target: Option<PromotionTarget>,
    #[serde(default)]
    pub first_message_id: Option<String>,
    /// Runtime marker for a promoting draft from a send in this app run.
    /// It counts in a comparison and is not in the file.
    #[serde(skip)]
    pub promotion_started_this_run: bool,
}

impl fmt::Debug for Draft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Draft")
            .field("draft_id", &self.draft_id)
            .field("environment_id", &self.environment_id)
            .field("project_id", &self.project_id)
            .field("created_at_ms", &self.created_at_ms)
            .field("text_len", &debug_text_len(&self.text))
            .field("configured_provider", &self.configured_provider)
            .field("model", &self.model)
            .field("permission_mode", &self.permission_mode)
            .field("promotion_target", &self.promotion_target)
            .field("first_message_id", &self.first_message_id)
            .field(
                "promotion_started_this_run",
                &self.promotion_started_this_run,
            )
            .finish()
    }
}

impl Draft {
    pub fn has_stored_choice(&self) -> bool {
        self.configured_provider.is_some() || self.model.is_some() || self.permission_mode.is_some()
    }

    pub fn is_promoting(&self) -> bool {
        self.promotion_target.is_some()
    }

    pub fn has_first_message_in_flight(&self) -> bool {
        self.first_message_id.is_some() || self.promotion_started_this_run
    }

    pub fn should_keep(&self) -> bool {
        !self.text.is_empty()
            || self.has_stored_choice()
            || self.is_promoting()
            || self.has_first_message_in_flight()
    }

    pub fn has_required_fields(&self) -> bool {
        !self.draft_id.is_empty() && !self.environment_id.is_empty() && !self.project_id.is_empty()
    }

    pub fn has_nonblank_text(&self) -> bool {
        self.text
            .chars()
            .any(|character| !character.is_whitespace())
    }

    pub fn is_empty_for_reuse(&self) -> bool {
        !self.has_nonblank_text() && !self.is_promoting()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftOpenError {
    Identity(IdError),
    MissingEnvironment,
}

impl DraftOpenError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Identity(error) => error.tag(),
            Self::MissingEnvironment => "draft-environment-missing",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Identity(error) => error.message(),
            Self::MissingEnvironment => "the environment of the draft is not known",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadTextKey {
    pub environment_id: String,
    pub thread_id: String,
}

impl ThreadTextKey {
    pub fn new(environment_id: impl Into<String>, thread_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            thread_id: thread_id.into(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTextEntry {
    pub text: String,
    #[serde(default)]
    pub message_id: Option<String>,
    /// Runtime marker for a copy offered in a notice in this app run.
    /// It counts in a comparison and is not in the file.
    #[serde(skip)]
    pub notice_offered: bool,
    /// Runtime marker for a copy saved by a send in this app run.
    /// It counts in a comparison and is not in the file.
    #[serde(skip)]
    pub sent_this_run: bool,
}

impl fmt::Debug for ThreadTextEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ThreadTextEntry")
            .field("text_len", &debug_text_len(&self.text))
            .field("message_id", &self.message_id)
            .field("notice_offered", &self.notice_offered)
            .field("sent_this_run", &self.sent_this_run)
            .finish()
    }
}

pub(crate) fn debug_text_len(text: &str) -> usize {
    text.chars().count()
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedThreadTexts {
    pub environments: BTreeMap<String, BTreeMap<String, Vec<ThreadTextEntry>>>,
}

impl SavedThreadTexts {
    pub fn entries(&self, key: &ThreadTextKey) -> &[ThreadTextEntry] {
        self.environments
            .get(&key.environment_id)
            .and_then(|threads| threads.get(&key.thread_id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn unsent_text(&self, key: &ThreadTextKey) -> Option<&str> {
        self.entries(key)
            .iter()
            .find(|entry| entry.message_id.is_none())
            .map(|entry| entry.text.as_str())
    }

    pub fn send_copy(&self, key: &ThreadTextKey, message_id: &str) -> Option<&str> {
        self.entries(key)
            .iter()
            .find(|entry| entry.message_id.as_deref() == Some(message_id))
            .map(|entry| entry.text.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalState {
    pub sidebar: SidebarState,
    pub drafts: BTreeMap<String, Draft>,
    pub thread_texts: SavedThreadTexts,
    pub last_model_choice: Option<LastModelChoice>,
}

pub fn set_sidebar(state: LocalState, sidebar: SidebarState) -> LocalState {
    LocalState { sidebar, ..state }
}

pub fn set_last_model_choice(
    state: LocalState,
    last_model_choice: Option<LastModelChoice>,
) -> LocalState {
    LocalState {
        last_model_choice,
        ..state
    }
}

pub fn put_draft(state: LocalState, draft: Draft) -> LocalState {
    let mut next = state;
    if draft.should_keep() {
        next.drafts.insert(draft.draft_id.clone(), draft);
    } else {
        next.drafts.remove(&draft.draft_id);
    }
    next
}

/// Change the text of one draft. The draft stays in memory even when it becomes empty.
pub fn set_draft_text(mut state: LocalState, draft_id: &str, text: String) -> LocalState {
    if let Some(draft) = state.drafts.get_mut(draft_id) {
        draft.text = text;
    }
    state
}

pub fn find_empty_project_draft<'a>(
    state: &'a LocalState,
    environment_id: &str,
    project_id: &str,
) -> Option<&'a Draft> {
    state.drafts.values().find(|draft| {
        draft.environment_id == environment_id
            && draft.project_id == project_id
            && draft.is_empty_for_reuse()
    })
}

pub fn make_empty_project_draft(
    draft_id: String,
    environment_id: &str,
    project_id: &str,
    created_at_ms: i64,
) -> Draft {
    Draft {
        draft_id,
        environment_id: environment_id.to_string(),
        project_id: project_id.to_string(),
        created_at_ms,
        text: String::new(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

pub fn open_or_create_project_draft(
    state: LocalState,
    environment_id: &str,
    project_id: &str,
    created_at_ms: i64,
    new_draft_id: impl FnOnce() -> Result<String, IdError>,
) -> Result<(LocalState, Draft), DraftOpenError> {
    if environment_id.trim().is_empty() {
        return Err(DraftOpenError::MissingEnvironment);
    }
    if let Some(existing) = find_empty_project_draft(&state, environment_id, project_id).cloned() {
        return Ok((state, existing));
    }
    let draft_id = new_draft_id().map_err(DraftOpenError::Identity)?;
    let draft = make_empty_project_draft(draft_id, environment_id, project_id, created_at_ms);
    let mut next = state;
    next.drafts.insert(draft.draft_id.clone(), draft.clone());
    Ok((next, draft))
}

pub fn remove_draft(state: LocalState, draft_id: &str) -> LocalState {
    let mut next = state;
    next.drafts.remove(draft_id);
    next
}

pub fn link_draft_for_send(
    state: LocalState,
    draft_id: &str,
    target: PromotionTarget,
    message_id: &str,
) -> LocalState {
    update_draft(state, draft_id, |draft| {
        draft.promotion_target = Some(target);
        draft.first_message_id = Some(message_id.to_string());
        draft.promotion_started_this_run = true;
    })
}

pub fn complete_draft_promotion(state: LocalState, draft_id: &str) -> LocalState {
    remove_draft(state, draft_id)
}

pub fn revert_draft_promotion(state: LocalState, draft_id: &str) -> LocalState {
    update_draft(state, draft_id, |draft| {
        draft.promotion_target = None;
        draft.first_message_id = None;
        draft.promotion_started_this_run = false;
    })
}

fn update_draft<F>(state: LocalState, draft_id: &str, change: F) -> LocalState
where
    F: FnOnce(&mut Draft),
{
    let Some(mut draft) = state.drafts.get(draft_id).cloned() else {
        return state;
    };
    change(&mut draft);
    let drafts = if draft.should_keep() {
        let mut drafts = state.drafts;
        drafts.insert(draft_id.to_string(), draft);
        drafts
    } else {
        let mut drafts = state.drafts;
        drafts.remove(draft_id);
        drafts
    };
    LocalState {
        sidebar: state.sidebar,
        drafts,
        thread_texts: state.thread_texts,
        last_model_choice: state.last_model_choice,
    }
}

/// Filter drafts to the records that belong in the saved file. Spec 14 B29, B30 and B167.
pub fn drafts_for_storage(drafts: &BTreeMap<String, Draft>) -> BTreeMap<String, Draft> {
    drafts
        .iter()
        .filter(|(_draft_id, draft)| draft.should_keep())
        .map(|(draft_id, draft)| (draft_id.clone(), draft.clone()))
        .collect()
}

pub fn prune_empty_drafts(state: LocalState) -> LocalState {
    let LocalState {
        sidebar,
        drafts,
        thread_texts,
        last_model_choice,
    } = state;
    let drafts = drafts_for_storage(&drafts);
    LocalState {
        sidebar,
        drafts,
        thread_texts,
        last_model_choice,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct PartSchedule {
    due_at_ms: Option<i64>,
    retries: u8,
    notified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WriteSchedule {
    sidebar: PartSchedule,
    drafts: PartSchedule,
    thread_texts: PartSchedule,
    last_choice: PartSchedule,
}

impl WriteSchedule {
    pub fn sidebar_due_at_ms(&self) -> Option<i64> {
        self.sidebar.due_at_ms
    }

    pub fn drafts_due_at_ms(&self) -> Option<i64> {
        self.drafts.due_at_ms
    }

    pub fn thread_texts_due_at_ms(&self) -> Option<i64> {
        self.thread_texts.due_at_ms
    }

    pub fn last_choice_due_at_ms(&self) -> Option<i64> {
        self.last_choice.due_at_ms
    }

    pub fn max_due_at_ms(&self) -> Option<i64> {
        [
            self.sidebar.due_at_ms,
            self.drafts.due_at_ms,
            self.thread_texts.due_at_ms,
            self.last_choice.due_at_ms,
        ]
        .into_iter()
        .flatten()
        .max()
    }

    pub fn has_pending(&self) -> bool {
        self.sidebar.due_at_ms.is_some()
            || self.drafts.due_at_ms.is_some()
            || self.thread_texts.due_at_ms.is_some()
            || self.last_choice.due_at_ms.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DueWrites {
    pub sidebar: bool,
    pub drafts: bool,
    pub thread_texts: bool,
    pub last_choice: bool,
}

impl DueWrites {
    pub fn any(self) -> bool {
        self.sidebar || self.drafts || self.thread_texts || self.last_choice
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            sidebar: self.sidebar || other.sidebar,
            drafts: self.drafts || other.drafts,
            thread_texts: self.thread_texts || other.thread_texts,
            last_choice: self.last_choice || other.last_choice,
        }
    }
}

pub fn schedule_sidebar_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        sidebar: PartSchedule {
            due_at_ms: Some(now_ms.saturating_add(SIDEBAR_WRITE_DELAY_MS)),
            ..state.sidebar
        },
        ..state
    }
}

pub fn schedule_draft_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        drafts: PartSchedule {
            due_at_ms: Some(now_ms.saturating_add(DRAFT_WRITE_DELAY_MS)),
            ..state.drafts
        },
        ..state
    }
}

pub fn schedule_thread_text_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        thread_texts: PartSchedule {
            due_at_ms: Some(now_ms.saturating_add(THREAD_TEXT_WRITE_DELAY_MS)),
            ..state.thread_texts
        },
        ..state
    }
}

pub fn schedule_last_choice_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        last_choice: PartSchedule {
            due_at_ms: Some(now_ms.saturating_add(LAST_CHOICE_WRITE_DELAY_MS)),
            ..state.last_choice
        },
        ..state
    }
}

pub fn cancel_thread_text_write(state: WriteSchedule) -> WriteSchedule {
    WriteSchedule {
        thread_texts: PartSchedule {
            due_at_ms: None,
            ..state.thread_texts
        },
        ..state
    }
}

pub fn reschedule_thread_text_now(state: WriteSchedule) -> WriteSchedule {
    WriteSchedule {
        thread_texts: PartSchedule {
            due_at_ms: Some(0),
            ..state.thread_texts
        },
        ..state
    }
}

pub fn reschedule_draft_now(state: WriteSchedule) -> WriteSchedule {
    WriteSchedule {
        drafts: PartSchedule {
            due_at_ms: Some(0),
            ..state.drafts
        },
        ..state
    }
}

pub fn take_due_writes(state: WriteSchedule, now_ms: i64) -> (WriteSchedule, DueWrites) {
    let sidebar_due = is_due(state.sidebar.due_at_ms, now_ms);
    let drafts_due = is_due(state.drafts.due_at_ms, now_ms);
    let thread_texts_due = is_due(state.thread_texts.due_at_ms, now_ms);
    let last_choice_due = is_due(state.last_choice.due_at_ms, now_ms);
    let next = WriteSchedule {
        sidebar: clear_if_due(state.sidebar, sidebar_due),
        drafts: clear_if_due(state.drafts, drafts_due),
        thread_texts: clear_if_due(state.thread_texts, thread_texts_due),
        last_choice: clear_if_due(state.last_choice, last_choice_due),
    };
    let due = DueWrites {
        sidebar: sidebar_due,
        drafts: drafts_due,
        thread_texts: thread_texts_due,
        last_choice: last_choice_due,
    };
    (next, due)
}

pub fn flush_writes(state: WriteSchedule) -> (WriteSchedule, DueWrites) {
    let due = DueWrites {
        sidebar: state.sidebar.due_at_ms.is_some(),
        drafts: state.drafts.due_at_ms.is_some(),
        thread_texts: state.thread_texts.due_at_ms.is_some(),
        last_choice: state.last_choice.due_at_ms.is_some(),
    };
    let next = WriteSchedule {
        sidebar: clear_if_due(state.sidebar, true),
        drafts: clear_if_due(state.drafts, true),
        thread_texts: clear_if_due(state.thread_texts, true),
        last_choice: clear_if_due(state.last_choice, true),
    };
    (next, due)
}

/// Record write outcomes, keep failed parts pending, and emit one notice per failure row.
pub fn record_write_outcomes(
    state: WriteSchedule,
    written: DueWrites,
    failed: DueWrites,
    now_ms: i64,
) -> (WriteSchedule, DueWrites) {
    let fast_at = now_ms.saturating_add(LOCAL_STATE_RETRY_DELAY_MS);
    let slow_at = now_ms.saturating_add(LOCAL_STATE_SLOW_RETRY_DELAY_MS);
    let (sidebar, notify_sidebar) = update_part(
        state.sidebar,
        written.sidebar,
        failed.sidebar,
        fast_at,
        slow_at,
    );
    let (drafts, notify_drafts) = update_part(
        state.drafts,
        written.drafts,
        failed.drafts,
        fast_at,
        slow_at,
    );
    let (thread_texts, notify_texts) = update_part(
        state.thread_texts,
        written.thread_texts,
        failed.thread_texts,
        fast_at,
        slow_at,
    );
    let (last_choice, notify_choice) = update_part(
        state.last_choice,
        written.last_choice,
        failed.last_choice,
        fast_at,
        slow_at,
    );
    let next = WriteSchedule {
        sidebar,
        drafts,
        thread_texts,
        last_choice,
    };
    let notify = DueWrites {
        sidebar: notify_sidebar,
        drafts: notify_drafts,
        thread_texts: notify_texts,
        last_choice: notify_choice,
    };
    (next, notify)
}

fn update_part(
    part: PartSchedule,
    written: bool,
    failed: bool,
    fast_at: i64,
    slow_at: i64,
) -> (PartSchedule, bool) {
    if failed {
        let at_limit = part.retries >= LOCAL_STATE_RETRY_LIMIT;
        let notify = at_limit && !part.notified;
        let retry_at = if at_limit { slow_at } else { fast_at };
        let next = PartSchedule {
            due_at_ms: part.due_at_ms.or(Some(retry_at)),
            retries: part.retries.saturating_add(1),
            notified: part.notified || notify,
        };
        (next, notify)
    } else if written {
        let next = PartSchedule {
            due_at_ms: part.due_at_ms,
            retries: 0,
            notified: false,
        };
        (next, false)
    } else {
        (part, false)
    }
}

fn is_due(deadline: Option<i64>, now_ms: i64) -> bool {
    match deadline {
        Some(due_at) => now_ms >= due_at,
        None => false,
    }
}

fn clear_if_due(part: PartSchedule, due: bool) -> PartSchedule {
    if due {
        PartSchedule {
            due_at_ms: None,
            ..part
        }
    } else {
        part
    }
}
