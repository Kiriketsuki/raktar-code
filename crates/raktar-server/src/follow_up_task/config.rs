use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use raktar_core::{
    EMERGENCY_STOP_ACTION_KIND, QueueKinds, QueuedAction, RELEASE_WORKER_ACTION_KIND,
    START_TURN_ACTION_KIND, STEER_ACTION_KIND, STOP_ACTION_KIND,
};
use uuid::Uuid;

#[cfg(feature = "test-support")]
use crate::test_actions::{TestActionExecutor, test_queue_kinds};
use crate::timestamp::{Clock, SystemClock};

pub const UNKNOWN_ACTION_KIND_ERROR: &str = "action kind is not readable";

pub trait ActionExecutor: Send + Sync + 'static {
    fn can_run(&self, kind: &str) -> bool;
    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

    fn cancel<'a>(
        &'a self,
        _action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}

pub(crate) fn with_turn_action_kinds(kinds: QueueKinds) -> QueueKinds {
    kinds
        .with_stop(STOP_ACTION_KIND)
        .with_stop(RELEASE_WORKER_ACTION_KIND)
        .with_stop(EMERGENCY_STOP_ACTION_KIND)
        .with_steer(STEER_ACTION_KIND)
        .with_start_run(START_TURN_ACTION_KIND)
        .with_start_run(STEER_ACTION_KIND)
        .with_start_override(STOP_ACTION_KIND)
        .with_start_override(RELEASE_WORKER_ACTION_KIND)
        .with_start_override(EMERGENCY_STOP_ACTION_KIND)
        .with_abort(EMERGENCY_STOP_ACTION_KIND)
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
