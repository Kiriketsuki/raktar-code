use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use raktar_core::{
    ANSWER_REQUEST_ACTION_KIND, CoreError, DecisionState, EMERGENCY_STOP_ACTION_KIND, QueuedAction,
    RELEASE_WORKER_ACTION_KIND, RunError, START_TURN_ACTION_KIND, STEER_ACTION_KIND,
    STOP_ACTION_KIND, StartTurnIds, SteerActionMode, decode_start_turn_ids, decode_steer_turn_ids,
};
use raktar_messages::{
    ApprovalDecision, FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply,
    TurnStartRequest, TurnStopReply, Value, record_field,
};

use crate::command_task::{CommandHandle, ProviderInputReply};
use crate::logging::COMPONENT;
use crate::provider_worker::{ProviderInput, ProviderWorkerHandle, TAG_REQUEST_NOT_FOUND};
use crate::store_task::{StoreHandle, StoreTaskError};
use crate::turn_start::{
    TurnStartError, resolve_turn_start, resolve_turn_steer_restart, unreadable_reason,
};

use super::config::ActionExecutor;

const NO_ACTIVE_TURN_TAG: &str = "no-active-turn";
const EVENT_ANSWER_REQUEST_NOT_FOUND: &str = "approval_answer_request_not_found";
const TURN_START_INPUTS_INVALID_TAG: &str = "turn-start-inputs-invalid";

#[derive(Debug, Clone, PartialEq, Eq)]
enum StartResolveFailure {
    Store(StoreTaskError),
    Unreadable {
        ids: Option<StartTurnIds>,
        error: FailureItem,
    },
}

#[derive(Clone, Default)]
pub(crate) struct ProviderSlot {
    inner: Arc<Mutex<Option<ProviderWorkerHandle>>>,
}

impl ProviderSlot {
    pub(crate) fn set(&self, handle: ProviderWorkerHandle) {
        let mut guard = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = Some(handle);
    }

    pub(crate) fn clear(&self) {
        let mut guard = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
    }

    pub(crate) fn handle(&self) -> Option<ProviderWorkerHandle> {
        let guard = match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.clone()
    }

    fn is_set(&self) -> bool {
        self.handle().is_some()
    }
}

pub(crate) struct TurnActionExecutor {
    store: StoreHandle,
    commands: CommandHandle,
    provider: ProviderSlot,
}

impl TurnActionExecutor {
    fn new(store: StoreHandle, commands: CommandHandle, provider: ProviderSlot) -> Self {
        Self {
            store,
            commands,
            provider,
        }
    }

    async fn execute_action(&self, action: &QueuedAction) -> Result<(), String> {
        match action.kind.as_str() {
            START_TURN_ACTION_KIND => self.execute_start(action).await,
            STEER_ACTION_KIND => self.execute_steer(action).await,
            STOP_ACTION_KIND => self.execute_stop(action).await,
            RELEASE_WORKER_ACTION_KIND => self.execute_release(action).await,
            EMERGENCY_STOP_ACTION_KIND => self.execute_emergency_stop(action).await,
            ANSWER_REQUEST_ACTION_KIND => self.execute_answer(action).await,
            _ => Err("action kind is not supported".to_string()),
        }
    }

    async fn execute_answer(&self, action: &QueuedAction) -> Result<(), String> {
        let request_id = action_text(action, "request_id")?;
        let decision = match action_text(action, "decision")?.as_str() {
            "approve" => ApprovalDecision::Approve,
            "decline" => ApprovalDecision::Decline,
            _ => return Err("approval decision is not valid".to_string()),
        };
        let provider = self
            .provider
            .handle()
            .ok_or_else(|| "provider worker is not started".to_string())?;
        match provider
            .answer_request(RequestAnswer {
                request_id: request_id.clone(),
                decision,
            })
            .await
        {
            RequestAnswerReply::Answered => Ok(()),
            RequestAnswerReply::Failed { error } if error.tag == TAG_REQUEST_NOT_FOUND => {
                log_answer_request_not_found(&request_id);
                Ok(())
            }
            RequestAnswerReply::Failed { error } => {
                Err(format!("{}: {}", error.tag, error.message))
            }
        }
    }

    async fn execute_start(&self, action: &QueuedAction) -> Result<(), String> {
        let provider = self
            .provider
            .handle()
            .ok_or_else(|| "provider worker is not started".to_string())?;
        let state = self
            .commands
            .decision_state()
            .await
            .map_err(|error| error.message().to_string())?;
        match resolve_start_action(&self.store, &state, action).await {
            Ok(Some(request)) => self.start_provider_turn(&provider, request).await,
            Ok(None) => Ok(()),
            Err(failure) => match *failure {
                StartResolveFailure::Store(error) => {
                    Err(format!("{}: {}", error.tag(), error.message()))
                }
                StartResolveFailure::Unreadable { ids, error } => match ids {
                    Some(ids) => {
                        self.report_turn_start_failed(ids.run_id, ids.attempt_id, error)
                            .await
                    }
                    None => {
                        log_unreadable_start_action(&error.tag);
                        Ok(())
                    }
                },
            },
        }
    }

    async fn execute_steer(&self, action: &QueuedAction) -> Result<(), String> {
        let ids = decode_steer_turn_ids(&action.request_body).map_err(|error| {
            let err = TurnStartError::Core(error);
            format!("{}: {}", err.tag(), err.message())
        })?;
        if ids.mode == SteerActionMode::Active {
            return Err("active steering is not supported by the provider worker".to_string());
        }
        let provider = self
            .provider
            .handle()
            .ok_or_else(|| "provider worker is not started".to_string())?;
        match provider.stop_turn_for_thread(&ids.thread_id).await {
            TurnStopReply::Stopped => {}
            TurnStopReply::Failed { error } if error.tag == NO_ACTIVE_TURN_TAG => {}
            TurnStopReply::Failed { error } => {
                return Err(format!("{}: {}", error.tag, error.message));
            }
        }
        let state = self
            .commands
            .decision_state()
            .await
            .map_err(|error| error.message().to_string())?;
        let request = match resolve_turn_steer_restart(&self.store, &state, action).await {
            Ok(request) => request,
            Err(TurnStartError::Core(CoreError::Run(
                RunError::ThreadDeleted
                | RunError::InvalidRunState { .. }
                | RunError::AttemptNotActive,
            ))) => return Ok(()),
            Err(TurnStartError::Store(error)) => {
                return Err(format!("{}: {}", error.tag(), error.message()));
            }
            Err(TurnStartError::Core(error)) => {
                return self
                    .report_turn_start_failed(
                        ids.run_id,
                        ids.attempt_id,
                        unreadable_failure(&error),
                    )
                    .await;
            }
        };
        self.start_provider_turn(&provider, request).await
    }

    async fn report_turn_start_failed(
        &self,
        run_id: String,
        attempt_id: String,
        error: FailureItem,
    ) -> Result<(), String> {
        match self
            .commands
            .submit_provider_input(ProviderInput::TurnStartFailed {
                run_id,
                attempt_id,
                error,
            })
            .await
        {
            Ok(ProviderInputReply::Accepted | ProviderInputReply::Refused) => Ok(()),
            Ok(ProviderInputReply::CommitFailed) => {
                Err("turn start failure commit failed".to_string())
            }
            Err(error) => Err(error.message().to_string()),
        }
    }

    async fn start_provider_turn(
        &self,
        provider: &ProviderWorkerHandle,
        request: TurnStartRequest,
    ) -> Result<(), String> {
        match provider.start_turn(request.clone()).await {
            TurnStartReply::Accepted { .. } => Ok(()),
            TurnStartReply::Failed { error } => {
                let failure = FailureItem {
                    tag: error.tag,
                    code: error.code,
                    message: error.message,
                };
                self.report_turn_start_failed(request.run_id, request.attempt_id, failure)
                    .await
            }
        }
    }

    async fn execute_stop(&self, action: &QueuedAction) -> Result<(), String> {
        let thread_id = action_text(action, "thread_id")?;
        let provider = self
            .provider
            .handle()
            .ok_or_else(|| "provider worker is not started".to_string())?;
        match provider.stop_turn_for_thread(&thread_id).await {
            TurnStopReply::Stopped => Ok(()),
            TurnStopReply::Failed { error } if error.tag == NO_ACTIVE_TURN_TAG => Ok(()),
            TurnStopReply::Failed { error } => Err(format!("{}: {}", error.tag, error.message)),
        }
    }

    async fn execute_release(&self, action: &QueuedAction) -> Result<(), String> {
        let thread_id = action_text(action, "thread_id")?;
        let Some(provider) = self.provider.handle() else {
            return Ok(());
        };
        if !provider.release_worker_orderly(&thread_id).await {
            log_worker_close_unconfirmed(RELEASE_WORKER_ACTION_KIND);
        }
        Ok(())
    }

    async fn execute_emergency_stop(&self, action: &QueuedAction) -> Result<(), String> {
        let thread_id = action_text(action, "thread_id")?;
        if let Some(provider) = self.provider.handle()
            && !provider.release_thread_worker(&thread_id).await
        {
            log_worker_close_unconfirmed(EMERGENCY_STOP_ACTION_KIND);
        }
        Ok(())
    }

    async fn cancel_action(&self, action: &QueuedAction) {
        if action.kind != START_TURN_ACTION_KIND && action.kind != STEER_ACTION_KIND {
            return;
        }
        let Ok(thread_id) = action_text(action, "thread_id") else {
            return;
        };
        if let Some(provider) = self.provider.handle() {
            let _ = provider.stop_turn_for_thread(&thread_id).await;
        }
    }
}

impl ActionExecutor for TurnActionExecutor {
    fn can_run(&self, kind: &str) -> bool {
        matches!(
            kind,
            START_TURN_ACTION_KIND
                | STEER_ACTION_KIND
                | STOP_ACTION_KIND
                | RELEASE_WORKER_ACTION_KIND
                | EMERGENCY_STOP_ACTION_KIND
                | ANSWER_REQUEST_ACTION_KIND
        )
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(self.execute_action(action))
    }

    fn cancel<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(self.cancel_action(action))
    }
}

struct CombinedActionExecutor {
    real: Arc<TurnActionExecutor>,
    fallback: Arc<dyn ActionExecutor>,
    provider: ProviderSlot,
}

impl CombinedActionExecutor {
    fn uses_real(&self, kind: &str) -> bool {
        self.provider.is_set() && self.real.can_run(kind)
    }
}

impl ActionExecutor for CombinedActionExecutor {
    fn can_run(&self, kind: &str) -> bool {
        self.uses_real(kind) || self.fallback.can_run(kind)
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        if self.uses_real(&action.kind) {
            self.real.execute(action)
        } else {
            self.fallback.execute(action)
        }
    }

    fn cancel<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        if self.uses_real(&action.kind) {
            self.real.cancel(action)
        } else {
            self.fallback.cancel(action)
        }
    }
}

pub(crate) fn combined_executor(
    fallback: Arc<dyn ActionExecutor>,
    provider: ProviderSlot,
    store: StoreHandle,
    commands: CommandHandle,
) -> Arc<dyn ActionExecutor> {
    let real = Arc::new(TurnActionExecutor::new(store, commands, provider.clone()));
    Arc::new(CombinedActionExecutor {
        real,
        fallback,
        provider,
    })
}

fn action_text(action: &QueuedAction, name: &str) -> Result<String, String> {
    match record_field(&action.request_body, name) {
        Ok(Value::Text(text)) => Ok(text.clone()),
        _ => Err(format!("missing action field: {name}")),
    }
}

fn log_worker_close_unconfirmed(action_kind: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = "worker_close_unconfirmed",
        action_kind = action_kind,
        message = "the provider worker did not close for the action"
    );
}

fn log_answer_request_not_found(request_id: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = EVENT_ANSWER_REQUEST_NOT_FOUND,
        request_id = request_id,
        message = "approval request was no longer pending when the answer ran"
    );
}

fn log_unreadable_start_action(error_tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = "start_action_inputs_unreadable",
        error_tag = error_tag,
        message = "the start action inputs could not be read"
    );
}

fn unreadable_failure(error: &CoreError) -> FailureItem {
    FailureItem {
        tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
        code: None,
        message: unreadable_reason(error).to_string(),
    }
}
async fn resolve_start_action(
    store: &StoreHandle,
    state: &DecisionState,
    action: &QueuedAction,
) -> Result<Option<TurnStartRequest>, Box<StartResolveFailure>> {
    match resolve_turn_start(store, state, action).await {
        Ok(request) => Ok(Some(request)),
        Err(TurnStartError::Core(CoreError::Run(RunError::ThreadDeleted))) => Ok(None),
        Err(TurnStartError::Store(error)) => Err(Box::new(StartResolveFailure::Store(error))),
        Err(TurnStartError::Core(error)) => Err(Box::new(StartResolveFailure::Unreadable {
            ids: decode_start_turn_ids(&action.request_body).ok(),
            error: unreadable_failure(&error),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_core::{
        ACTIVITY_ITEM_RECORD_KIND, ATTEMPT_CREATED_EVENT, Command, CreateProject, CreateThread,
        DeleteThread, DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
        ProviderCheckResult, RUN_CREATED_EVENT, RecordProviderCheck, SendMessage,
        WORK_STYLE_NORMAL, apply, decide, decide_send_message, record_provider_check,
    };
    use raktar_messages::{ActionStatus, ReadModelChange as MessageReadModelChange};
    use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};

    const PROJECT_ID: &str = "proj-1";
    const THREAD_ID: &str = "thread-1";
    const RUN_ID: &str = "run-1";
    const ATTEMPT_ID: &str = "attempt-1";
    const MESSAGE_ID: &str = "msg-1";
    const TIME: &str = "2027-01-01T00:00:00Z";
    const TEST_UNIX_SECONDS: i64 = 1_798_761_600;
    const TEST_UNIX_MILLIS: i64 = 1_798_761_600_000;

    fn apply_all(mut state: DecisionState, events: &[raktar_messages::Event]) -> DecisionState {
        for event in events {
            state = apply(state, event).expect("apply event");
        }
        state
    }

    fn seeded_project_state() -> DecisionState {
        let state = DecisionState::default();
        let provider = record_provider_check(
            &state,
            &RecordProviderCheck {
                command_id: "cmd-prov".to_string(),
                event_id: "evt-prov".to_string(),
                stream: "environment:env-1".to_string(),
                occurred_at: TIME.to_string(),
                provider_id: LOCAL_PROVIDER_ID.to_string(),
                checked_at: TIME.to_string(),
                result: ProviderCheckResult::CheckSuccess {
                    agent_version: None,
                    models: None,
                },
            },
        )
        .expect("provider check");
        let state = apply_all(state, &[provider.event]);
        let project = decide(
            &state,
            &Command::CreateProject(CreateProject {
                command_id: "cmd-proj".to_string(),
                event_id: "evt-proj".to_string(),
                stream: "environment:env-1".to_string(),
                occurred_at: TIME.to_string(),
                project_id: PROJECT_ID.to_string(),
                title: "Project".to_string(),
                workspace_root: "/work/project".to_string(),
            }),
        )
        .expect("create project");
        apply_all(state, &project.events)
    }

    fn seeded_thread_state() -> DecisionState {
        let state = seeded_project_state();
        let thread = decide(
            &state,
            &Command::CreateThread(CreateThread {
                command_id: "cmd-thread".to_string(),
                event_id: "evt-thread".to_string(),
                occurred_at: TIME.to_string(),
                thread_id: THREAD_ID.to_string(),
                project_id: PROJECT_ID.to_string(),
                title: "Thread".to_string(),
                provider: LOCAL_PROVIDER_ID.to_string(),
                model: "default".to_string(),
                permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
                work_style: WORK_STYLE_NORMAL.to_string(),
            }),
        )
        .expect("create thread");
        apply_all(state, &thread.events)
    }

    fn seeded_state_and_send() -> (DecisionState, raktar_core::RunDecision) {
        let state = seeded_thread_state();
        let send = decide_send_message(
            &state,
            &SendMessage {
                command_id: "cmd-send".to_string(),
                event_id: "evt-send".to_string(),
                occurred_at: TIME.to_string(),
                thread_id: THREAD_ID.to_string(),
                run_id: RUN_ID.to_string(),
                attempt_id: ATTEMPT_ID.to_string(),
                message_id: MESSAGE_ID.to_string(),
                text: "Hello".to_string(),
                delivery: DeliveryChoice::Automatic,
                message_id_exists: false,
                open_items: Vec::new(),
            },
        )
        .expect("send message");
        (apply_all(state, &send.events), send)
    }

    fn message_read_model_change(send: &raktar_core::RunDecision) -> ReadModelChange {
        send.read_model_changes
            .iter()
            .find_map(|change| match change {
                MessageReadModelChange::Put {
                    kind,
                    key,
                    record_text,
                    thread_id,
                    place,
                } if kind == ACTIVITY_ITEM_RECORD_KIND && key == MESSAGE_ID => {
                    Some(ReadModelChange::Put {
                        kind: kind.clone(),
                        key: key.clone(),
                        record_text: record_text.clone(),
                        thread_id: thread_id.clone(),
                        place: (*place).map(|value| value as i64),
                    })
                }
                _ => None,
            })
            .expect("message read model change")
    }

    fn queued_start_action(send: &raktar_core::RunDecision) -> QueuedAction {
        let request = &send.queued_actions[0];
        QueuedAction {
            action_id: request.action_id.clone(),
            command_id: "cmd-send".to_string(),
            thread_id: request.thread_id.clone(),
            kind: request.kind.clone(),
            request_body: request.request_body.clone(),
            status: ActionStatus::Running,
            attempt_count: 1,
            available_at_ms: TEST_UNIX_MILLIS,
            owner: Some("worker-1".to_string()),
            created_at_ms: TEST_UNIX_MILLIS,
            updated_at_ms: TEST_UNIX_MILLIS,
            completed_at_ms: None,
            last_error: None,
        }
    }

    async fn store_with_message_row(
        name: &str,
        send: &raktar_core::RunDecision,
    ) -> (std::path::PathBuf, StoreHandle, tokio::task::JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!(
            "raktar-turn-executor-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store = Store::open(dir.join("raktar.db")).expect("open store");
        let (handle, join) = StoreHandle::spawn(store, false);
        handle
            .commit(CommitRequest {
                command_id: "cmd-seed-message".to_string(),
                target_kind: TargetKind::Thread,
                target: THREAD_ID.to_string(),
                target_stream: format!("thread:{THREAD_ID}"),
                command_name: "test.seed".to_string(),
                accepted_at: TEST_UNIX_SECONDS,
                status: CommandStatus::Accepted,
                error: None,
                reply_text: None,
                events: Vec::new(),
                read_model_changes: vec![message_read_model_change(send)],
                queued_actions: Vec::new(),
            })
            .await
            .expect("commit message row");
        (dir, handle, join)
    }

    #[tokio::test]
    async fn b26_b27_missing_thread_is_not_treated_as_success() {
        let (_state, send) = seeded_state_and_send();
        let action = queued_start_action(&send);
        let mut orphan = DecisionState::default();
        for event in &send.events {
            if event.event_type == RUN_CREATED_EVENT || event.event_type == ATTEMPT_CREATED_EVENT {
                orphan = apply(orphan, event).expect("apply run or attempt");
            }
        }
        assert!(orphan.thread(THREAD_ID).is_none());
        let (dir, store, join) = store_with_message_row("missing-thread", &send).await;
        let result = resolve_start_action(&store, &orphan, &action).await;
        assert!(
            result.is_err(),
            "missing thread with existing run and attempt must fail, not succeed"
        );
        store.shutdown().await;
        // Wait for the store task to release the database before removing the temp folder.
        let _ = join.await;
        // Best-effort cleanup of the temporary test folder.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b26_deleted_thread_skips_turn_start_cleanly() {
        let (state, send) = seeded_state_and_send();
        let action = queued_start_action(&send);
        let delete = decide(
            &state,
            &Command::DeleteThread(DeleteThread {
                command_id: "cmd-delete".to_string(),
                event_id: "evt-delete".to_string(),
                occurred_at: TIME.to_string(),
                thread_id: THREAD_ID.to_string(),
                open_items: Vec::new(),
            }),
        )
        .expect("delete thread");
        let after_delete = apply_all(state, &delete.events);
        assert!(
            after_delete
                .thread(THREAD_ID)
                .is_some_and(|thread| thread.deleted_at.is_some())
        );
        let (dir, store, join) = store_with_message_row("deleted-thread", &send).await;
        let result = resolve_start_action(&store, &after_delete, &action).await;
        assert_eq!(result, Ok(None));
        store.shutdown().await;
        // Wait for the store task to release the database before removing the temp folder.
        let _ = join.await;
        // Best-effort cleanup of the temporary test folder.
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn store_with_optional_row(
        name: &str,
        row: Option<ReadModelChange>,
    ) -> (std::path::PathBuf, StoreHandle, tokio::task::JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!(
            "raktar-turn-executor-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store = Store::open(dir.join("raktar.db")).expect("open store");
        let (handle, join) = StoreHandle::spawn(store, false);
        if let Some(change) = row {
            handle
                .commit(CommitRequest {
                    command_id: "cmd-seed-row".to_string(),
                    target_kind: TargetKind::Thread,
                    target: THREAD_ID.to_string(),
                    target_stream: format!("thread:{THREAD_ID}"),
                    command_name: "test.seed".to_string(),
                    accepted_at: TEST_UNIX_SECONDS,
                    status: CommandStatus::Accepted,
                    error: None,
                    reply_text: None,
                    events: Vec::new(),
                    read_model_changes: vec![change],
                    queued_actions: Vec::new(),
                })
                .await
                .expect("commit test row");
        }
        (dir, handle, join)
    }

    fn expected_start_ids() -> StartTurnIds {
        StartTurnIds {
            thread_id: THREAD_ID.to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            user_message_id: MESSAGE_ID.to_string(),
        }
    }

    async fn finish_test_store(
        dir: std::path::PathBuf,
        store: StoreHandle,
        join: tokio::task::JoinHandle<()>,
    ) {
        store.shutdown().await;
        // Wait for the store task to release the database before removing the temp folder.
        let _ = join.await;
        // Best-effort cleanup of the temporary test folder.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn missing_user_message_row_returns_unreadable_failure() {
        let (state, send) = seeded_state_and_send();
        let action = queued_start_action(&send);
        let (dir, store, join) = store_with_optional_row("missing-message", None).await;
        let result = resolve_start_action(&store, &state, &action).await;
        assert_eq!(
            result,
            Err(Box::new(StartResolveFailure::Unreadable {
                ids: Some(expected_start_ids()),
                error: FailureItem {
                    tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
                    code: None,
                    message: "The user message for this turn could not be read.".to_string(),
                },
            }))
        );
        finish_test_store(dir, store, join).await;
    }

    #[tokio::test]
    async fn corrupt_user_message_row_returns_unreadable_failure() {
        let (state, send) = seeded_state_and_send();
        let action = queued_start_action(&send);
        let corrupt_row = ReadModelChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: MESSAGE_ID.to_string(),
            record_text: "not-a-valid-record".to_string(),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(1),
        };
        let (dir, store, join) =
            store_with_optional_row("corrupt-message", Some(corrupt_row)).await;
        let result = resolve_start_action(&store, &state, &action).await;
        assert_eq!(
            result,
            Err(Box::new(StartResolveFailure::Unreadable {
                ids: Some(expected_start_ids()),
                error: FailureItem {
                    tag: TURN_START_INPUTS_INVALID_TAG.to_string(),
                    code: None,
                    message: "The stored turn input could not be decoded.".to_string(),
                },
            }))
        );
        finish_test_store(dir, store, join).await;
    }

    #[cfg(feature = "test-support")]
    #[tokio::test]
    async fn store_read_failure_returns_store_failure() {
        let (state, send) = seeded_state_and_send();
        let action = queued_start_action(&send);
        let (dir, store, join) = store_with_message_row("store-read-fault", &send).await;
        store.fail_next_reads_for_kind(ACTIVITY_ITEM_RECORD_KIND, 1);
        let result = resolve_start_action(&store, &state, &action).await;
        assert_eq!(
            result,
            Err(Box::new(StartResolveFailure::Store(
                StoreTaskError::Unavailable
            )))
        );
        assert_eq!(store.read_failure_count(ACTIVITY_ITEM_RECORD_KIND), 1);
        finish_test_store(dir, store, join).await;
    }
}
