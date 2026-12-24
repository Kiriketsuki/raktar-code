//! Deduplication of running check requests by command id (spec 03 B46).

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};

use tokio::sync::watch;

use crate::logging::COMPONENT;

const LOCK_POISONED_EVENT: &str = "http_check_in_flight_lock_poisoned";
const LOCK_POISONED_MESSAGE: &str = "in-flight check request map lock is poisoned";
const CHECK_WAITERS_GONE_EVENT: &str = "http_check_waiters_gone";
const CHECK_WAITERS_GONE_MESSAGE: &str = "no waiting client remains for the finished check request";
const CHECK_TASK_ENDED_ERROR: &str = "check-request-task-ended";

type InFlightMap = HashMap<String, watch::Receiver<Option<CheckRequestOutcome>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CheckRequestOutcome {
    Stored {
        outcome_sequence: i64,
        reply_text: String,
    },
    Conflict,
    UnknownProvider {
        message: String,
        reason: String,
    },
    Failed {
        error_tag: &'static str,
    },
    CommandFailed {
        error_tag: &'static str,
    },
}

pub(super) enum CheckSlot {
    Leader {
        guard: CheckRunGuard,
        waiter: watch::Receiver<Option<CheckRequestOutcome>>,
    },
    Waiter(watch::Receiver<Option<CheckRequestOutcome>>),
}

#[derive(Clone, Default)]
pub(super) struct InFlightCheckRequests {
    entries: Arc<StdMutex<InFlightMap>>,
}

impl InFlightCheckRequests {
    pub(super) fn claim(&self, command_id: &str) -> CheckSlot {
        let mut guard = lock_map(&self.entries);
        if let Some(receiver) = guard.get(command_id) {
            return CheckSlot::Waiter(receiver.clone());
        }
        let (sender, receiver) = watch::channel(None);
        guard.insert(command_id.to_string(), receiver.clone());
        CheckSlot::Leader {
            guard: CheckRunGuard {
                entries: Arc::clone(&self.entries),
                command_id: command_id.to_string(),
                sender: Some(sender),
                finished: false,
            },
            waiter: receiver,
        }
    }

    pub(super) async fn wait(
        mut receiver: watch::Receiver<Option<CheckRequestOutcome>>,
    ) -> CheckRequestOutcome {
        match receiver.wait_for(Option::is_some).await {
            Ok(value) => value.clone().unwrap_or(CheckRequestOutcome::CommandFailed {
                error_tag: CHECK_TASK_ENDED_ERROR,
            }),
            Err(_) => CheckRequestOutcome::CommandFailed {
                error_tag: CHECK_TASK_ENDED_ERROR,
            },
        }
    }
}

pub(super) struct CheckRunGuard {
    entries: Arc<StdMutex<InFlightMap>>,
    command_id: String,
    sender: Option<watch::Sender<Option<CheckRequestOutcome>>>,
    finished: bool,
}

impl CheckRunGuard {
    pub(super) fn finish(mut self, outcome: CheckRequestOutcome) {
        self.remove_entry();
        if let Some(sender) = self.sender.take()
            && sender.send(Some(outcome)).is_err()
        {
            tracing::debug!(
                component = COMPONENT,
                event = CHECK_WAITERS_GONE_EVENT,
                command_id = self.command_id.as_str(),
                message = CHECK_WAITERS_GONE_MESSAGE
            );
        }
    }

    fn remove_entry(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        lock_map(&self.entries).remove(&self.command_id);
    }
}

impl Drop for CheckRunGuard {
    fn drop(&mut self) {
        self.remove_entry();
    }
}

fn lock_map(entries: &Arc<StdMutex<InFlightMap>>) -> MutexGuard<'_, InFlightMap> {
    match entries.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::debug!(
                component = COMPONENT,
                event = LOCK_POISONED_EVENT,
                message = LOCK_POISONED_MESSAGE
            );
            poisoned.into_inner()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CHECK_TASK_ENDED_ERROR, CheckRequestOutcome, CheckSlot, InFlightCheckRequests};

    #[tokio::test]
    async fn b46_waiter_receives_outcome_and_entry_is_cleared_after_finish() {
        let map = InFlightCheckRequests::default();
        let CheckSlot::Leader {
            guard,
            waiter: leader_waiter,
        } = map.claim("cmd-1")
        else {
            panic!("first claim must be leader");
        };
        let CheckSlot::Waiter(second_waiter) = map.claim("cmd-1") else {
            panic!("second claim must wait");
        };
        let expected = CheckRequestOutcome::Stored {
            outcome_sequence: 7,
            reply_text: "[]".to_string(),
        };
        let second_task = tokio::spawn(InFlightCheckRequests::wait(second_waiter));
        guard.finish(expected.clone());
        assert_eq!(InFlightCheckRequests::wait(leader_waiter).await, expected);
        assert_eq!(second_task.await.expect("second waiter"), expected);
        assert!(matches!(map.claim("cmd-1"), CheckSlot::Leader { .. }));
    }

    #[tokio::test]
    async fn b46_dropped_waiter_ends_wait_without_blocking_other_waiters() {
        let map = InFlightCheckRequests::default();
        let CheckSlot::Leader {
            guard,
            waiter: leader_waiter,
        } = map.claim("cmd-2")
        else {
            panic!("first claim must be leader");
        };
        let CheckSlot::Waiter(dropped_waiter) = map.claim("cmd-2") else {
            panic!("second claim must wait");
        };
        let CheckSlot::Waiter(active_waiter) = map.claim("cmd-2") else {
            panic!("third claim must wait");
        };
        let dropped_task = tokio::spawn(InFlightCheckRequests::wait(dropped_waiter));
        dropped_task.abort();
        let _ = dropped_task.await;
        let expected = CheckRequestOutcome::Stored {
            outcome_sequence: 3,
            reply_text: "[]".to_string(),
        };
        let active_task = tokio::spawn(InFlightCheckRequests::wait(active_waiter));
        guard.finish(expected.clone());
        assert_eq!(InFlightCheckRequests::wait(leader_waiter).await, expected);
        assert_eq!(active_task.await.expect("active waiter"), expected);
    }

    #[tokio::test]
    async fn b46_failed_outcome_reaches_waiter_and_allows_new_leader() {
        let map = InFlightCheckRequests::default();
        let CheckSlot::Leader {
            guard,
            waiter: leader_waiter,
        } = map.claim("cmd-3")
        else {
            panic!("first claim must be leader");
        };
        let CheckSlot::Waiter(second_waiter) = map.claim("cmd-3") else {
            panic!("second claim must wait");
        };
        let failure = CheckRequestOutcome::Failed {
            error_tag: "ready-check-request-failed",
        };
        let second_task = tokio::spawn(InFlightCheckRequests::wait(second_waiter));
        guard.finish(failure.clone());
        assert_eq!(InFlightCheckRequests::wait(leader_waiter).await, failure);
        assert_eq!(second_task.await.expect("second waiter"), failure);
        assert!(matches!(map.claim("cmd-3"), CheckSlot::Leader { .. }));
    }

    #[tokio::test]
    async fn b46_dropped_leader_guard_clears_entry_and_wakes_waiter() {
        let map = InFlightCheckRequests::default();
        let CheckSlot::Leader {
            guard,
            waiter: leader_waiter,
        } = map.claim("cmd-4")
        else {
            panic!("first claim must be leader");
        };
        let CheckSlot::Waiter(second_waiter) = map.claim("cmd-4") else {
            panic!("second claim must wait");
        };
        drop(guard);
        let expected = CheckRequestOutcome::CommandFailed {
            error_tag: CHECK_TASK_ENDED_ERROR,
        };
        assert_eq!(InFlightCheckRequests::wait(leader_waiter).await, expected);
        assert_eq!(InFlightCheckRequests::wait(second_waiter).await, expected);
        assert!(matches!(map.claim("cmd-4"), CheckSlot::Leader { .. }));
    }
}
