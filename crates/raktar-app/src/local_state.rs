use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SIDEBAR_WRITE_DELAY_MS: i64 = 500;
pub const DRAFT_WRITE_DELAY_MS: i64 = 300;
pub const DEFAULT_PROJECT_EXPANDED: bool = true;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarState {
    pub expanded_projects: BTreeMap<String, bool>,
    pub project_order: Vec<String>,
    pub last_visit_times: BTreeMap<String, i64>,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromotionTarget {
    pub environment_id: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
}

impl Draft {
    pub fn has_stored_choice(&self) -> bool {
        self.configured_provider.is_some() || self.model.is_some() || self.permission_mode.is_some()
    }

    pub fn is_promoting(&self) -> bool {
        self.promotion_target.is_some()
    }

    pub fn should_keep(&self) -> bool {
        !self.text.is_empty() || self.has_stored_choice() || self.is_promoting()
    }

    pub fn has_required_fields(&self) -> bool {
        !self.draft_id.is_empty() && !self.environment_id.is_empty() && !self.project_id.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalState {
    pub sidebar: SidebarState,
    pub drafts: BTreeMap<String, Draft>,
}

pub fn set_sidebar(state: LocalState, sidebar: SidebarState) -> LocalState {
    LocalState { sidebar, ..state }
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

pub fn remove_draft(state: LocalState, draft_id: &str) -> LocalState {
    let mut next = state;
    next.drafts.remove(draft_id);
    next
}

pub fn link_draft_to_thread(
    state: LocalState,
    draft_id: &str,
    target: PromotionTarget,
) -> LocalState {
    update_draft(state, draft_id, |draft| {
        draft.promotion_target = Some(target);
    })
}

pub fn complete_draft_promotion(state: LocalState, draft_id: &str) -> LocalState {
    remove_draft(state, draft_id)
}

pub fn revert_draft_promotion(state: LocalState, draft_id: &str) -> LocalState {
    update_draft(state, draft_id, |draft| {
        draft.promotion_target = None;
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
    }
}

pub fn prune_empty_drafts(state: LocalState) -> LocalState {
    let LocalState { sidebar, drafts } = state;
    let drafts = drafts
        .into_iter()
        .filter(|(_draft_id, draft)| draft.should_keep())
        .collect();
    LocalState { sidebar, drafts }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WriteSchedule {
    sidebar_due_at_ms: Option<i64>,
    drafts_due_at_ms: Option<i64>,
}

impl WriteSchedule {
    pub fn sidebar_due_at_ms(&self) -> Option<i64> {
        self.sidebar_due_at_ms
    }

    pub fn drafts_due_at_ms(&self) -> Option<i64> {
        self.drafts_due_at_ms
    }

    pub fn has_pending(&self) -> bool {
        self.sidebar_due_at_ms.is_some() || self.drafts_due_at_ms.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DueWrites {
    pub sidebar: bool,
    pub drafts: bool,
}

impl DueWrites {
    pub fn any(self) -> bool {
        self.sidebar || self.drafts
    }
}

pub fn schedule_sidebar_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        sidebar_due_at_ms: Some(now_ms.saturating_add(SIDEBAR_WRITE_DELAY_MS)),
        drafts_due_at_ms: state.drafts_due_at_ms,
    }
}

pub fn schedule_draft_write(state: WriteSchedule, now_ms: i64) -> WriteSchedule {
    WriteSchedule {
        sidebar_due_at_ms: state.sidebar_due_at_ms,
        drafts_due_at_ms: Some(now_ms.saturating_add(DRAFT_WRITE_DELAY_MS)),
    }
}

pub fn take_due_writes(state: WriteSchedule, now_ms: i64) -> (WriteSchedule, DueWrites) {
    let sidebar_due = is_due(state.sidebar_due_at_ms, now_ms);
    let drafts_due = is_due(state.drafts_due_at_ms, now_ms);
    let next = WriteSchedule {
        sidebar_due_at_ms: keep_pending(state.sidebar_due_at_ms, sidebar_due),
        drafts_due_at_ms: keep_pending(state.drafts_due_at_ms, drafts_due),
    };
    let due = DueWrites {
        sidebar: sidebar_due,
        drafts: drafts_due,
    };
    (next, due)
}

pub fn flush_writes(state: WriteSchedule) -> (WriteSchedule, DueWrites) {
    let due = DueWrites {
        sidebar: state.sidebar_due_at_ms.is_some(),
        drafts: state.drafts_due_at_ms.is_some(),
    };
    (WriteSchedule::default(), due)
}

fn is_due(deadline: Option<i64>, now_ms: i64) -> bool {
    match deadline {
        Some(due_at) => now_ms >= due_at,
        None => false,
    }
}

fn keep_pending(deadline: Option<i64>, due: bool) -> Option<i64> {
    if due { None } else { deadline }
}
