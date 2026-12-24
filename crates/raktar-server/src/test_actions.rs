use std::future::Future;
use std::pin::Pin;

use raktar_core::{QueueKinds, QueuedAction};

use crate::follow_up_task::ActionExecutor;

pub const TEST_SUCCEED_KIND: &str = "test.succeed";
pub const TEST_FAIL_KIND: &str = "test.fail";
pub const TEST_START_RUN_KIND: &str = "test.start_run";
pub const TEST_STOP_KIND: &str = raktar_core::STOP_ACTION_KIND;
pub const TEST_STEER_KIND: &str = raktar_core::STEER_ACTION_KIND;
pub const TEST_REPEATABLE_KIND: &str = "test.repeatable";
pub const TEST_PROCESS_BOUND_KIND: &str = "test.process_bound";
pub const TEST_READABLE_KINDS: &[&str] = &[
    TEST_SUCCEED_KIND,
    TEST_FAIL_KIND,
    TEST_START_RUN_KIND,
    TEST_STOP_KIND,
    TEST_STEER_KIND,
    TEST_REPEATABLE_KIND,
    TEST_PROCESS_BOUND_KIND,
    raktar_core::EMERGENCY_STOP_ACTION_KIND,
];

pub fn test_queue_kinds() -> QueueKinds {
    QueueKinds::default()
        .with_stop(TEST_STOP_KIND)
        .with_steer(TEST_STEER_KIND)
        .with_start_run(TEST_START_RUN_KIND)
        .with_process_bound(TEST_PROCESS_BOUND_KIND)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TestActionExecutor;

impl ActionExecutor for TestActionExecutor {
    fn can_run(&self, kind: &str) -> bool {
        TEST_READABLE_KINDS.contains(&kind)
    }

    fn execute<'a>(
        &'a self,
        action: &'a QueuedAction,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        let result = match action.kind.as_str() {
            TEST_FAIL_KIND | TEST_START_RUN_KIND => Err(format!("{} failed", action.kind)),
            kind if TEST_READABLE_KINDS.contains(&kind) => Ok(()),
            _ => Err("unknown action kind".to_string()),
        };
        Box::pin(async move { result })
    }
}
