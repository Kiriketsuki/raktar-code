use raktar_messages::{ActionStatus, Value};

pub const RETRY_BASE_DELAY_MS: i64 = 100;
pub const RETRY_MAX_DELAY_MS: i64 = 30_000;
pub const MAX_ACTION_ATTEMPTS: u64 = 5;
pub const PROCESS_ENDED_REASON: &str = "server process ended";
pub const STOP_ACTION_KIND: &str = "turn.stop";
pub const STEER_ACTION_KIND: &str = "turn.steer";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QueueKinds {
    pub stop: Vec<String>,
    pub steer: Vec<String>,
    pub start_run: Vec<String>,
    pub process_bound: Vec<String>,
    pub start_override: Vec<String>,
    pub abort: Vec<String>,
}

impl QueueKinds {
    pub fn with_stop(mut self, kind: &str) -> Self {
        self.stop.push(kind.to_string());
        self
    }

    pub fn with_steer(mut self, kind: &str) -> Self {
        self.steer.push(kind.to_string());
        self
    }

    pub fn with_start_run(mut self, kind: &str) -> Self {
        self.start_run.push(kind.to_string());
        self
    }

    pub fn with_process_bound(mut self, kind: &str) -> Self {
        self.process_bound.push(kind.to_string());
        self
    }

    pub fn with_start_override(mut self, kind: &str) -> Self {
        self.start_override.push(kind.to_string());
        self
    }

    pub fn with_abort(mut self, kind: &str) -> Self {
        self.abort.push(kind.to_string());
        self
    }

    fn is_stop(&self, kind: &str) -> bool {
        contains_kind(&self.stop, kind)
    }

    fn is_steer(&self, kind: &str) -> bool {
        contains_kind(&self.steer, kind)
    }

    fn is_start_run(&self, kind: &str) -> bool {
        contains_kind(&self.start_run, kind)
    }

    fn is_process_bound(&self, kind: &str) -> bool {
        contains_kind(&self.process_bound, kind)
    }

    fn is_start_override(&self, kind: &str) -> bool {
        contains_kind(&self.start_override, kind)
    }

    fn is_abort(&self, kind: &str) -> bool {
        contains_kind(&self.abort, kind)
    }
}

fn contains_kind(kinds: &[String], kind: &str) -> bool {
    kinds.iter().any(|item| item == kind)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedAction {
    pub action_id: String,
    pub command_id: String,
    pub thread_id: String,
    pub kind: String,
    pub request_body: Value,
    pub status: ActionStatus,
    pub attempt_count: u64,
    pub available_at_ms: i64,
    pub owner: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub completed_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionQueue {
    kinds: QueueKinds,
    actions: Vec<QueuedAction>,
}

impl ActionQueue {
    pub fn new(kinds: QueueKinds) -> Self {
        Self {
            kinds,
            actions: Vec::new(),
        }
    }

    pub fn with_actions(kinds: QueueKinds, actions: Vec<QueuedAction>) -> Self {
        Self { kinds, actions }
    }

    pub fn actions(&self) -> &[QueuedAction] {
        &self.actions
    }

    pub fn action(&self, action_id: &str) -> Option<&QueuedAction> {
        self.actions
            .iter()
            .find(|action| action.action_id == action_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionQueueError {
    ActionNotFound {
        action_id: String,
    },
    NotOwner {
        action_id: String,
        owner: Option<String>,
    },
    InvalidStatus {
        action_id: String,
        status: ActionStatus,
    },
    ThreadBusy {
        thread_id: String,
    },
    NotYetAvailable {
        action_id: String,
        available_at_ms: i64,
        now_ms: i64,
    },
    Overflow,
}

pub fn enqueue(state: ActionQueue, action: QueuedAction) -> ActionQueue {
    let mut next = state;
    let duplicate = next
        .actions
        .iter()
        .any(|existing| existing.action_id == action.action_id);
    if !duplicate {
        next.actions.push(action);
    }
    next
}

pub fn retry_delay_ms(attempt_count: u64) -> i64 {
    let exponent = attempt_count.saturating_sub(1);
    let Ok(shift) = u32::try_from(exponent) else {
        return RETRY_MAX_DELAY_MS;
    };
    let Some(multiplier) = 1_i64.checked_shl(shift) else {
        return RETRY_MAX_DELAY_MS;
    };
    match RETRY_BASE_DELAY_MS.checked_mul(multiplier) {
        Some(delay) if delay < RETRY_MAX_DELAY_MS => delay,
        _ => RETRY_MAX_DELAY_MS,
    }
}

pub fn next_eligible_action(
    state: ActionQueue,
    thread_id: &str,
    now_ms: i64,
) -> (ActionQueue, Option<QueuedAction>) {
    let Some(candidate) = pending_candidate(&state, thread_id) else {
        return (state, None);
    };
    if blocked_by_running(&state, thread_id, &candidate.kind) {
        return (state, None);
    }
    let next = (candidate.available_at_ms <= now_ms).then(|| candidate.clone());
    (state, next)
}

pub fn stop_exception(
    state: ActionQueue,
    thread_id: &str,
    now_ms: i64,
) -> (ActionQueue, Option<QueuedAction>) {
    let (state, candidate) = next_eligible_action(state, thread_id, now_ms);
    let stop = match candidate {
        Some(action) if state.kinds.is_stop(&action.kind) => Some(action),
        _ => None,
    };
    (state, stop)
}

fn blocked_by_running(state: &ActionQueue, thread_id: &str, kind: &str) -> bool {
    let candidate_is_stop = state.kinds.is_stop(kind);
    let candidate_overrides_start = state.kinds.is_start_override(kind);
    let candidate_aborts = state.kinds.is_abort(kind);
    state.actions.iter().any(|action| {
        action.thread_id == thread_id
            && action.status == ActionStatus::Running
            && !(candidate_is_stop && state.kinds.is_steer(&action.kind))
            && !(candidate_overrides_start && state.kinds.is_start_run(&action.kind))
            && !(candidate_is_stop && state.kinds.is_stop(&action.kind))
            && !candidate_aborts
    })
}

fn pending_candidate<'a>(state: &'a ActionQueue, thread_id: &str) -> Option<&'a QueuedAction> {
    let mut pending: Vec<&QueuedAction> = state
        .actions
        .iter()
        .filter(|action| action.thread_id == thread_id && action.status == ActionStatus::Pending)
        .collect();
    pending.sort_by(|left, right| action_order(left, right));
    if let Some(action) = pending
        .iter()
        .copied()
        .find(|action| state.kinds.is_abort(&action.kind))
    {
        return Some(action);
    }
    let first = pending.first().copied()?;
    if state.kinds.is_stop(&first.kind) || !state.kinds.is_steer(&first.kind) {
        return Some(first);
    }
    for action in pending.iter().copied().skip(1) {
        if state.kinds.is_stop(&action.kind) {
            return Some(action);
        }
        if !state.kinds.is_steer(&action.kind) {
            break;
        }
    }
    Some(first)
}

fn action_order(left: &QueuedAction, right: &QueuedAction) -> std::cmp::Ordering {
    left.created_at_ms
        .cmp(&right.created_at_ms)
        .then_with(|| left.action_id.cmp(&right.action_id))
}

pub fn claim(
    state: ActionQueue,
    action_id: &str,
    owner: &str,
    now_ms: i64,
) -> (ActionQueue, Result<(), ActionQueueError>) {
    let Some(index) = find_index(&state, action_id) else {
        return (state, Err(action_not_found(action_id)));
    };
    let Some(action) = state.actions.get(index) else {
        return (state, Err(action_not_found(action_id)));
    };
    if action.status != ActionStatus::Pending {
        let failure = ActionQueueError::InvalidStatus {
            action_id: action.action_id.clone(),
            status: action.status,
        };
        return (state, Err(failure));
    }
    if action.available_at_ms > now_ms {
        let failure = ActionQueueError::NotYetAvailable {
            action_id: action.action_id.clone(),
            available_at_ms: action.available_at_ms,
            now_ms,
        };
        return (state, Err(failure));
    }
    let thread_id = action.thread_id.clone();
    if blocked_by_running(&state, &thread_id, &action.kind) {
        return (state, Err(ActionQueueError::ThreadBusy { thread_id }));
    }
    let Some(next_attempt) = action.attempt_count.checked_add(1) else {
        return (state, Err(ActionQueueError::Overflow));
    };
    let next_owner = owner.to_string();
    let next = mutate_action(state, index, |action| {
        action.status = ActionStatus::Running;
        action.owner = Some(next_owner);
        action.attempt_count = next_attempt;
        action.updated_at_ms = now_ms;
        action.completed_at_ms = None;
    });
    (next, Ok(()))
}

pub fn record_success(
    state: ActionQueue,
    action_id: &str,
    owner: &str,
    now_ms: i64,
) -> (ActionQueue, Result<(), ActionQueueError>) {
    let index = match running_owner_index(&state, action_id, owner) {
        Ok(index) => index,
        Err(error) => return (state, Err(error)),
    };
    let next = mutate_action(state, index, |action| {
        action.status = ActionStatus::Succeeded;
        action.owner = None;
        action.updated_at_ms = now_ms;
        action.completed_at_ms = Some(now_ms);
    });
    (next, Ok(()))
}

pub fn record_failure(
    state: ActionQueue,
    action_id: &str,
    owner: &str,
    error: &str,
    now_ms: i64,
) -> (ActionQueue, Result<(), ActionQueueError>) {
    let index = match running_owner_index(&state, action_id, owner) {
        Ok(index) => index,
        Err(error) => return (state, Err(error)),
    };
    let Some(action) = state.actions.get(index) else {
        return (state, Err(action_not_found(action_id)));
    };
    let exact_attempt = action.attempt_count >= MAX_ACTION_ATTEMPTS;
    // The final failure case of spec 03 B36 waits for spec 03 Q1.
    let retries_forever = state.kinds.is_start_run(&action.kind);
    let terminal_failure = exact_attempt && !retries_forever;
    let available_at_ms = if terminal_failure {
        action.available_at_ms
    } else {
        let delay = retry_delay_ms(action.attempt_count);
        match now_ms.checked_add(delay) {
            Some(value) => value,
            None => return (state, Err(ActionQueueError::Overflow)),
        }
    };
    let next_error = error.to_string();
    let next = mutate_action(state, index, |action| {
        action.status = if terminal_failure {
            ActionStatus::Failed
        } else {
            ActionStatus::Pending
        };
        action.owner = None;
        action.updated_at_ms = now_ms;
        action.last_error = Some(next_error);
        if terminal_failure {
            action.completed_at_ms = Some(now_ms);
        } else {
            action.available_at_ms = available_at_ms;
            action.completed_at_ms = None;
        }
    });
    (next, Ok(()))
}

pub fn cancel_action(
    state: ActionQueue,
    action_id: &str,
    reason: &str,
    now_ms: i64,
) -> (ActionQueue, Result<(), ActionQueueError>) {
    let Some(index) = find_index(&state, action_id) else {
        return (state, Err(action_not_found(action_id)));
    };
    let Some(action) = state.actions.get(index) else {
        return (state, Err(action_not_found(action_id)));
    };
    if !matches!(action.status, ActionStatus::Pending | ActionStatus::Running) {
        let failure = ActionQueueError::InvalidStatus {
            action_id: action.action_id.clone(),
            status: action.status,
        };
        return (state, Err(failure));
    }
    let next_reason = reason.to_string();
    let next = mutate_action(state, index, |action| {
        action.status = ActionStatus::Cancelled;
        action.owner = None;
        action.updated_at_ms = now_ms;
        action.completed_at_ms = Some(now_ms);
        action.last_error = Some(next_reason);
    });
    (next, Ok(()))
}

pub fn fail_unknown_kind(
    state: ActionQueue,
    action_id: &str,
    error: &str,
    now_ms: i64,
) -> (ActionQueue, Result<(), ActionQueueError>) {
    let Some(index) = find_index(&state, action_id) else {
        return (state, Err(action_not_found(action_id)));
    };
    let Some(action) = state.actions.get(index) else {
        return (state, Err(action_not_found(action_id)));
    };
    if !matches!(action.status, ActionStatus::Pending | ActionStatus::Running) {
        let failure = ActionQueueError::InvalidStatus {
            action_id: action.action_id.clone(),
            status: action.status,
        };
        return (state, Err(failure));
    }
    let next_error = error.to_string();
    let next = mutate_action(state, index, |action| {
        action.status = ActionStatus::Failed;
        action.owner = None;
        action.updated_at_ms = now_ms;
        action.completed_at_ms = Some(now_ms);
        action.last_error = Some(next_error);
    });
    (next, Ok(()))
}

pub fn startup_recovery(state: ActionQueue, now_ms: i64) -> ActionQueue {
    let ActionQueue { kinds, actions } = state;
    let recovered = actions
        .into_iter()
        .map(|mut action| {
            let process_bound_cancel =
                matches!(action.status, ActionStatus::Pending | ActionStatus::Running)
                    && kinds.is_process_bound(&action.kind);
            let begun_start_cancel =
                action.status == ActionStatus::Running && kinds.is_start_run(&action.kind);
            if process_bound_cancel || begun_start_cancel {
                action.status = ActionStatus::Cancelled;
                action.owner = None;
                action.updated_at_ms = now_ms;
                action.completed_at_ms = Some(now_ms);
                action.last_error = Some(PROCESS_ENDED_REASON.to_string());
            } else if action.status == ActionStatus::Running {
                action.status = ActionStatus::Pending;
                action.owner = None;
                action.updated_at_ms = now_ms;
                action.completed_at_ms = None;
            }
            action
        })
        .collect();
    ActionQueue {
        kinds,
        actions: recovered,
    }
}

fn find_index(state: &ActionQueue, action_id: &str) -> Option<usize> {
    state
        .actions
        .iter()
        .position(|action| action.action_id == action_id)
}

fn action_not_found(action_id: &str) -> ActionQueueError {
    ActionQueueError::ActionNotFound {
        action_id: action_id.to_string(),
    }
}

fn running_owner_index(
    state: &ActionQueue,
    action_id: &str,
    owner: &str,
) -> Result<usize, ActionQueueError> {
    let Some(index) = find_index(state, action_id) else {
        return Err(action_not_found(action_id));
    };
    let Some(action) = state.actions.get(index) else {
        return Err(action_not_found(action_id));
    };
    if action.owner.as_deref() != Some(owner) {
        return Err(ActionQueueError::NotOwner {
            action_id: action.action_id.clone(),
            owner: action.owner.clone(),
        });
    }
    if action.status != ActionStatus::Running {
        return Err(ActionQueueError::InvalidStatus {
            action_id: action.action_id.clone(),
            status: action.status,
        });
    }
    Ok(index)
}

fn mutate_action<F>(mut state: ActionQueue, index: usize, change: F) -> ActionQueue
where
    F: FnOnce(&mut QueuedAction),
{
    if let Some(action) = state.actions.get_mut(index) {
        change(action);
    }
    state
}
