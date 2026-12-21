use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use raktar_core::{
    ActionQueue, ActionQueueError, QueueKinds, QueuedAction, cancel_action, claim, enqueue,
    fail_unknown_kind, next_eligible_action, record_failure, record_success, startup_recovery,
};
use raktar_messages::{MessageError, VALUE_VERSION, read, write};
use raktar_store::{ActionRecord, ActionStatus as StoreActionStatus, Store};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::command_task::{CommandError, CommandHandle, FollowUpOutcome, FollowUpResult};
use crate::logging::COMPONENT;
use crate::store_task::{StoreHandle, StoreTaskError};
#[cfg(feature = "test-support")]
use crate::test_actions::{TestActionExecutor, test_queue_kinds};
use crate::timestamp::{Clock, ClockError, SystemClock};

pub const UNKNOWN_ACTION_KIND_ERROR: &str = "action kind is not readable";

pub trait ActionExecutor: Send + Sync + 'static {
    fn can_run(&self, kind: &str) -> bool;
    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

#[derive(Clone)]
pub struct FollowUpConfig {
    pub clock: Arc<dyn Clock>,
    pub executor: Arc<dyn ActionExecutor>,
    pub kinds: QueueKinds,
    pub owner_id: String,
}

#[cfg(feature = "test-support")]
impl Default for FollowUpConfig {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            executor: Arc::new(TestActionExecutor),
            kinds: test_queue_kinds(),
            owner_id: format!("follow-up-{}", Uuid::new_v4()),
        }
    }
}

#[cfg(not(feature = "test-support"))]
impl Default for FollowUpConfig {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            executor: Arc::new(UnsupportedActionExecutor),
            kinds: QueueKinds::default(),
            owner_id: format!("follow-up-{}", Uuid::new_v4()),
        }
    }
}

#[cfg(not(feature = "test-support"))]
#[derive(Debug, Clone, Copy, Default)]
struct UnsupportedActionExecutor;

#[cfg(not(feature = "test-support"))]
impl ActionExecutor for UnsupportedActionExecutor {
    fn can_run(&self, _kind: &str) -> bool {
        false
    }

    fn execute<'a>(
        &'a self,
        _action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err("action kind is not supported".to_string()) })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpTaskError {
    Clock(ClockError),
    Store(StoreTaskError),
    Command(CommandError),
    Message(MessageError),
    Queue(ActionQueueError),
    CorruptRow,
    Closed,
}

impl FollowUpTaskError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Clock(error) => error.tag(),
            Self::Store(error) => error.tag(),
            Self::Command(error) => error.tag(),
            Self::Message(MessageError::Write(_)) => "message-encode-failed",
            Self::Message(MessageError::Read(_)) => "message-decode-failed",
            Self::Message(_) => "message-decode-failed",
            Self::Queue(error) => queue_error_tag(error),
            Self::CorruptRow => "action-row-invalid",
            Self::Closed => "follow-up-task-closed",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Clock(error) => error.message(),
            Self::Store(error) => error.message(),
            Self::Command(error) => error.message(),
            Self::Message(_) => "action codec failed",
            Self::Queue(_) => "action queue rule refused the change",
            Self::CorruptRow => "stored follow-up action row is invalid",
            Self::Closed => "follow-up task is closed",
        }
    }
}

fn queue_error_tag(error: &ActionQueueError) -> &'static str {
    match error {
        ActionQueueError::ActionNotFound { .. } => "action-not-found",
        ActionQueueError::NotOwner { .. } => "action-owner-mismatch",
        ActionQueueError::InvalidStatus { .. } => "action-status-invalid",
        ActionQueueError::ThreadBusy { .. } => "action-thread-busy",
        ActionQueueError::NotYetAvailable { .. } => "action-not-available",
        ActionQueueError::Overflow => "action-value-overflow",
    }
}

enum FollowUpControl {
    // Wake rechecks the queue after an injected test clock moves.
    #[cfg(feature = "test-support")]
    Wake,
    CommittedActions {
        actions: Vec<ActionRecord>,
    },
    Cancel {
        action_id: String,
        reason: String,
    },
}

#[derive(Clone)]
pub struct FollowUpHandle {
    control: mpsc::UnboundedSender<FollowUpControl>,
}

impl FollowUpHandle {
    #[cfg(feature = "test-support")]
    pub fn wake(&self) -> Result<(), FollowUpTaskError> {
        self.control
            .send(FollowUpControl::Wake)
            .map_err(|_| FollowUpTaskError::Closed)
    }

    pub fn enqueue_actions(&self, actions: Vec<ActionRecord>) -> Result<(), FollowUpTaskError> {
        if actions.is_empty() {
            return Ok(());
        }
        self.control
            .send(FollowUpControl::CommittedActions { actions })
            .map_err(|_| FollowUpTaskError::Closed)
    }

    pub fn cancel(&self, action_id: &str, reason: &str) -> Result<(), FollowUpTaskError> {
        self.control
            .send(FollowUpControl::Cancel {
                action_id: action_id.to_string(),
                reason: reason.to_string(),
            })
            .map_err(|_| FollowUpTaskError::Closed)
    }
}

pub struct FollowUpSystem {
    handle: FollowUpHandle,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<Result<(), FollowUpTaskError>>>,
}

impl FollowUpSystem {
    pub(crate) fn spawn(
        queue: ActionQueue,
        store: StoreHandle,
        command: CommandHandle,
        config: FollowUpConfig,
    ) -> Self {
        let (control_tx, control_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let join = tokio::spawn(run_task(
            queue,
            store,
            command,
            config,
            control_rx,
            shutdown_rx,
        ));
        Self {
            handle: FollowUpHandle {
                control: control_tx,
            },
            shutdown: Some(shutdown_tx),
            join: Some(join),
        }
    }

    pub fn handle(&self) -> FollowUpHandle {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) {
        if let Some(sender) = self.shutdown.take()
            && sender.send(()).is_err()
        {
            tracing::debug!(
                component = COMPONENT,
                event = "follow_up_shutdown_channel_closed",
                message = "follow-up task already stopped"
            );
        }
        if let Some(join) = self.join.take() {
            match join.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "follow_up_task_join_error",
                        error_tag = error.tag(),
                        message = error.message()
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "follow_up_task_join_failed",
                        message = "follow-up task did not exit cleanly"
                    );
                }
            }
        }
    }
}

async fn run_task(
    queue: ActionQueue,
    store: StoreHandle,
    command: CommandHandle,
    config: FollowUpConfig,
    control: mpsc::UnboundedReceiver<FollowUpControl>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), FollowUpTaskError> {
    let result = run_follow_up(queue, store, command, config, control, shutdown).await;
    if let Err(error) = &result {
        tracing::error!(
            component = COMPONENT,
            event = "follow_up_task_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
    result
}

async fn run_follow_up(
    mut queue: ActionQueue,
    store: StoreHandle,
    command: CommandHandle,
    config: FollowUpConfig,
    mut control: mpsc::UnboundedReceiver<FollowUpControl>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), FollowUpTaskError> {
    let mut shutdown = Box::pin(shutdown);
    loop {
        queue = drain_control(queue, &mut control, &store, &command, &config).await?;
        let now = config.clock.now().map_err(FollowUpTaskError::Clock)?;
        let (next_queue, candidate) = select_eligible(queue, now.unix_millis);
        queue = next_queue;
        match candidate {
            Some(action) => {
                queue = process_action(
                    queue,
                    action,
                    &store,
                    &command,
                    &config,
                    now.unix_millis,
                    &mut control,
                )
                .await?;
            }
            None => {
                let wait_ms = next_wait_ms(&queue, now.unix_millis);
                tokio::select! {
                    result = &mut shutdown => return finish_on_shutdown(result),
                    message = control.recv() => {
                        let Some(message) = message else { return Ok(()); };
                        let current = config.clock.now().map_err(FollowUpTaskError::Clock)?.unix_millis;
                        let (next, _) =
                            apply_control(queue, message, &store, &command, current).await?;
                        queue = next;
                    }
                    _ = sleep_ms(wait_ms), if wait_ms.is_some() => {}
                }
            }
        }
    }
}

fn finish_on_shutdown(
    result: Result<(), oneshot::error::RecvError>,
) -> Result<(), FollowUpTaskError> {
    if result.is_err() {
        log_shutdown_sender_dropped();
    }
    Ok(())
}

async fn drain_control(
    mut queue: ActionQueue,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
) -> Result<ActionQueue, FollowUpTaskError> {
    while let Ok(message) = control.try_recv() {
        let now_ms = config
            .clock
            .now()
            .map_err(FollowUpTaskError::Clock)?
            .unix_millis;
        let (next, _) = apply_control(queue, message, store, command, now_ms).await?;
        queue = next;
    }
    Ok(queue)
}

fn log_shutdown_sender_dropped() {
    tracing::debug!(
        component = COMPONENT,
        event = "follow_up_shutdown_sender_dropped",
        message = "shutdown sender dropped"
    );
}

async fn sleep_ms(wait_ms: Option<i64>) {
    let millis = wait_ms.unwrap_or_default();
    if let Ok(duration) = u64::try_from(millis) {
        tokio::time::sleep(Duration::from_millis(duration)).await;
    }
}

async fn process_action(
    mut queue: ActionQueue,
    action: QueuedAction,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    now_ms: i64,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
) -> Result<ActionQueue, FollowUpTaskError> {
    if !config.executor.can_run(&action.kind) {
        return fail_unreadable(queue, &action.action_id, store, command, now_ms).await;
    }
    let (claimed_state, result) = claim(queue, &action.action_id, &config.owner_id, now_ms);
    handle_rule_result(result)?;
    let claimed = find_action(&claimed_state, &action.action_id)?;
    persist_action(store, &claimed).await?;
    queue = claimed_state;
    let mut execution = config.executor.execute(&claimed);
    let outcome = loop {
        tokio::select! {
            result = &mut execution => break result,
            message = control.recv() => {
                let Some(message) = message else { return Err(FollowUpTaskError::Closed); };
                let current = config.clock.now().map_err(FollowUpTaskError::Clock)?.unix_millis;
                let (next, cancelled) =
                    apply_control(queue, message, store, command, current).await?;
                queue = next;
                if cancelled.as_deref() == Some(claimed.action_id.as_str()) {
                    return Ok(queue);
                }
            }
        }
    };
    finish_claimed(
        queue,
        &claimed.action_id,
        &config.owner_id,
        outcome,
        config,
        store,
        command,
    )
    .await
}

async fn finish_claimed(
    queue: ActionQueue,
    action_id: &str,
    owner_id: &str,
    outcome: Result<(), String>,
    config: &FollowUpConfig,
    store: &StoreHandle,
    command: &CommandHandle,
) -> Result<ActionQueue, FollowUpTaskError> {
    let finished_at = config
        .clock
        .now()
        .map_err(FollowUpTaskError::Clock)?
        .unix_millis;
    let (next, result, follow_outcome) = match outcome {
        Ok(()) => {
            let (next, result) = record_success(queue, action_id, owner_id, finished_at);
            (next, result, FollowUpOutcome::Succeeded)
        }
        Err(error) => {
            let (next, result) = record_failure(queue, action_id, owner_id, &error, finished_at);
            (next, result, FollowUpOutcome::Failed(error))
        }
    };
    handle_rule_result(result)?;
    let stored = find_action(&next, action_id)?;
    persist_action(store, &stored).await?;
    send_follow_up_result(command, follow_up_result(&stored, follow_outcome)).await?;
    Ok(next)
}

async fn fail_unreadable(
    queue: ActionQueue,
    action_id: &str,
    store: &StoreHandle,
    command: &CommandHandle,
    now_ms: i64,
) -> Result<ActionQueue, FollowUpTaskError> {
    let error = UNKNOWN_ACTION_KIND_ERROR.to_string();
    let (next, result) = fail_unknown_kind(queue, action_id, &error, now_ms);
    handle_rule_result(result)?;
    let stored = find_action(&next, action_id)?;
    persist_action(store, &stored).await?;
    send_follow_up_result(
        command,
        follow_up_result(&stored, FollowUpOutcome::Unreadable(error)),
    )
    .await?;
    Ok(next)
}

async fn apply_control(
    queue: ActionQueue,
    message: FollowUpControl,
    store: &StoreHandle,
    command: &CommandHandle,
    now_ms: i64,
) -> Result<(ActionQueue, Option<String>), FollowUpTaskError> {
    match message {
        #[cfg(feature = "test-support")]
        FollowUpControl::Wake => Ok((queue, None)),
        FollowUpControl::CommittedActions { actions } => {
            let mut next = queue;
            for row in &actions {
                let action = decode_action(row)?;
                next = enqueue(next, action);
            }
            Ok((next, None))
        }
        FollowUpControl::Cancel { action_id, reason } => {
            let (next, result) = cancel_action(queue, &action_id, &reason, now_ms);
            match result {
                Ok(()) => {
                    let stored = find_action(&next, &action_id)?;
                    persist_action(store, &stored).await?;
                    send_follow_up_result(
                        command,
                        follow_up_result(&stored, FollowUpOutcome::Cancelled(reason)),
                    )
                    .await?;
                    Ok((next, Some(action_id)))
                }
                Err(error) => {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "action_cancel_refused",
                        action_id = action_id.as_str(),
                        error_tag = queue_error_tag(&error),
                        message = "follow-up cancellation was refused"
                    );
                    Ok((next, None))
                }
            }
        }
    }
}

fn select_eligible(mut queue: ActionQueue, now_ms: i64) -> (ActionQueue, Option<QueuedAction>) {
    let mut threads: Vec<String> = Vec::new();
    for action in queue.actions() {
        if !threads.contains(&action.thread_id) {
            threads.push(action.thread_id.clone());
        }
    }
    let mut best: Option<QueuedAction> = None;
    for thread_id in threads {
        let (next_state, candidate) = next_eligible_action(queue, &thread_id, now_ms);
        queue = next_state;
        if let Some(candidate) = candidate {
            let replace = match &best {
                Some(current) => action_order_key(&candidate) < action_order_key(current),
                None => true,
            };
            if replace {
                best = Some(candidate);
            }
        }
    }
    (queue, best)
}

fn action_order_key(action: &QueuedAction) -> (i64, &str) {
    (action.created_at_ms, action.action_id.as_str())
}

fn next_wait_ms(queue: &ActionQueue, now_ms: i64) -> Option<i64> {
    queue
        .actions()
        .iter()
        .filter(|action| {
            action.status == raktar_messages::ActionStatus::Pending
                && action.available_at_ms > now_ms
        })
        .map(|action| action.available_at_ms.saturating_sub(now_ms))
        .min()
}

fn find_action(queue: &ActionQueue, action_id: &str) -> Result<QueuedAction, FollowUpTaskError> {
    queue
        .action(action_id)
        .cloned()
        .ok_or(FollowUpTaskError::CorruptRow)
}

fn handle_rule_result(result: Result<(), ActionQueueError>) -> Result<(), FollowUpTaskError> {
    result.map_err(FollowUpTaskError::Queue)
}

async fn persist_action(
    store: &StoreHandle,
    action: &QueuedAction,
) -> Result<(), FollowUpTaskError> {
    let record = encode_action(action)?;
    store
        .save_action(record)
        .await
        .map_err(FollowUpTaskError::Store)
}

async fn send_follow_up_result(
    command: &CommandHandle,
    result: FollowUpResult,
) -> Result<(), FollowUpTaskError> {
    command
        .submit_follow_up_result(result)
        .await
        .map_err(FollowUpTaskError::Command)
}

fn follow_up_result(action: &QueuedAction, outcome: FollowUpOutcome) -> FollowUpResult {
    FollowUpResult {
        action_id: action.action_id.clone(),
        thread_id: action.thread_id.clone(),
        kind: action.kind.clone(),
        outcome,
    }
}

pub(crate) fn prepare_queue(
    store: &mut Store,
    kinds: &QueueKinds,
    now_ms: i64,
) -> Result<ActionQueue, FollowUpTaskError> {
    let rows = store
        .actions()
        .map_err(|error| FollowUpTaskError::Store(StoreTaskError::Store(error)))?;
    let mut actions = Vec::with_capacity(rows.len());
    for row in &rows {
        actions.push(decode_action(row)?);
    }
    let queue = startup_recovery(ActionQueue::with_actions(kinds.clone(), actions), now_ms);
    for action in queue.actions() {
        save_if_changed(store, &rows, action)?;
    }
    Ok(queue)
}

fn save_if_changed(
    store: &mut Store,
    rows: &[ActionRecord],
    action: &QueuedAction,
) -> Result<(), FollowUpTaskError> {
    let Some(previous) = rows.iter().find(|row| row.action_id == action.action_id) else {
        return Ok(());
    };
    let next = encode_action(action)?;
    if next != *previous {
        store
            .save_action(&next)
            .map_err(|error| FollowUpTaskError::Store(StoreTaskError::Store(error)))?;
    }
    Ok(())
}

fn decode_action(row: &ActionRecord) -> Result<QueuedAction, FollowUpTaskError> {
    let decoded = read(&row.request_body)
        .map_err(|error| FollowUpTaskError::Message(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(FollowUpTaskError::Message(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    Ok(QueuedAction {
        action_id: row.action_id.clone(),
        command_id: row.command_id.clone(),
        thread_id: row.thread_id.clone(),
        kind: row.kind.clone(),
        request_body: decoded.value,
        status: to_message_status(row.status),
        attempt_count: u64::try_from(row.attempt_count)
            .map_err(|_| FollowUpTaskError::CorruptRow)?,
        available_at_ms: row.available_at,
        owner: row.owner.clone(),
        created_at_ms: row.created_at,
        updated_at_ms: row.updated_at,
        completed_at_ms: row.completed_at,
        last_error: row.last_error.clone(),
    })
}

fn encode_action(action: &QueuedAction) -> Result<ActionRecord, FollowUpTaskError> {
    let request_body = write(&action.request_body, VALUE_VERSION)
        .map_err(|error| FollowUpTaskError::Message(MessageError::Write(error)))?;
    let attempt_count =
        i64::try_from(action.attempt_count).map_err(|_| FollowUpTaskError::CorruptRow)?;
    Ok(ActionRecord {
        action_id: action.action_id.clone(),
        command_id: action.command_id.clone(),
        thread_id: action.thread_id.clone(),
        kind: action.kind.clone(),
        request_body,
        status: to_store_status(action.status),
        attempt_count,
        available_at: action.available_at_ms,
        owner: action.owner.clone(),
        created_at: action.created_at_ms,
        updated_at: action.updated_at_ms,
        completed_at: action.completed_at_ms,
        last_error: action.last_error.clone(),
    })
}

fn to_message_status(status: StoreActionStatus) -> raktar_messages::ActionStatus {
    match status {
        StoreActionStatus::Pending => raktar_messages::ActionStatus::Pending,
        StoreActionStatus::Running => raktar_messages::ActionStatus::Running,
        StoreActionStatus::Succeeded => raktar_messages::ActionStatus::Succeeded,
        StoreActionStatus::Failed => raktar_messages::ActionStatus::Failed,
        StoreActionStatus::Cancelled => raktar_messages::ActionStatus::Cancelled,
    }
}

fn to_store_status(status: raktar_messages::ActionStatus) -> StoreActionStatus {
    match status {
        raktar_messages::ActionStatus::Pending => StoreActionStatus::Pending,
        raktar_messages::ActionStatus::Running => StoreActionStatus::Running,
        raktar_messages::ActionStatus::Succeeded => StoreActionStatus::Succeeded,
        raktar_messages::ActionStatus::Failed => StoreActionStatus::Failed,
        raktar_messages::ActionStatus::Cancelled => StoreActionStatus::Cancelled,
    }
}
