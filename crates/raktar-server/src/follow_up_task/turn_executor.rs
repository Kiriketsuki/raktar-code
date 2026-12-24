use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use raktar_core::{
    ANSWER_REQUEST_ACTION_KIND, CoreError, EMERGENCY_STOP_ACTION_KIND, QueuedAction,
    RELEASE_WORKER_ACTION_KIND, START_TURN_ACTION_KIND, STOP_ACTION_KIND, ThreadError,
};
use raktar_messages::{
    ApprovalDecision, FailureItem, RequestAnswer, RequestAnswerReply, TurnStartReply,
    TurnStopReply, Value, record_field,
};

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::provider_worker::{ProviderInput, ProviderWorkerHandle, TAG_REQUEST_NOT_FOUND};
use crate::store_task::StoreHandle;
use crate::turn_start::{TurnStartError, resolve_turn_start};

use super::config::ActionExecutor;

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
                request_id,
                decision,
            })
            .await
        {
            RequestAnswerReply::Answered => Ok(()),
            RequestAnswerReply::Failed { error } if error.tag == TAG_REQUEST_NOT_FOUND => Ok(()),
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
        let request = match resolve_turn_start(&self.store, &state, action).await {
            Ok(request) => request,
            Err(TurnStartError::Core(CoreError::Thread(ThreadError::ThreadNotFound))) => {
                return Ok(());
            }
            Err(error) => return Err(format!("{}: {}", error.tag(), error.message())),
        };
        match provider.start_turn(request.clone()).await {
            TurnStartReply::Accepted { .. } => Ok(()),
            TurnStartReply::Failed { error } => self
                .commands
                .submit_provider_input(ProviderInput::TurnStartFailed {
                    run_id: request.run_id,
                    attempt_id: request.attempt_id,
                    error: FailureItem {
                        tag: error.tag,
                        code: error.code,
                        message: error.message,
                    },
                })
                .await
                .map(|_reply| ())
                .map_err(|error| error.message().to_string()),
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
            TurnStopReply::Failed { error } if error.tag == "no-active-turn" => Ok(()),
            TurnStopReply::Failed { error } => Err(format!("{}: {}", error.tag, error.message)),
        }
    }

    async fn execute_release(&self, action: &QueuedAction) -> Result<(), String> {
        // The full release rule is issue #427 and the emergency stop command is issue #368.
        let thread_id = action_text(action, "thread_id")?;
        let Some(provider) = self.provider.handle() else {
            return Ok(());
        };
        if !provider.close_worker_for_thread(&thread_id).await {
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
        if action.kind != START_TURN_ACTION_KIND {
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
