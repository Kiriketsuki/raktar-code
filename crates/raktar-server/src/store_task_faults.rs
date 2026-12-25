use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use raktar_store::{Store, StoreError};
use tokio::sync::oneshot;

use crate::logging::COMPONENT;
use crate::store_task::{StoreHandle, StoreTaskError};

pub(crate) enum StoreTestAction {
    CapPages {
        reply: oneshot::Sender<Result<i64, StoreError>>,
    },
    SetMaxPageCount {
        pages: i64,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    FailNextCommitWithSqliteCode {
        code: i32,
        reply: oneshot::Sender<()>,
    },
}

impl StoreHandle {
    pub async fn cap_pages_for_test(&self) -> Result<i64, StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.send_test_action(StoreTestAction::CapPages { reply })
            .await?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn set_max_page_count_for_test(&self, pages: i64) -> Result<(), StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.send_test_action(StoreTestAction::SetMaxPageCount { pages, reply })
            .await?;
        match reply_rx.await {
            Ok(result) => result.map_err(StoreTaskError::Store),
            Err(_) => Err(StoreTaskError::Unavailable),
        }
    }

    pub async fn fail_next_commit_with_sqlite_code(&self, code: i32) -> Result<(), StoreTaskError> {
        let (reply, reply_rx) = oneshot::channel();
        self.send_test_action(StoreTestAction::FailNextCommitWithSqliteCode { code, reply })
            .await?;
        reply_rx.await.map_err(|_| StoreTaskError::Unavailable)
    }
}

pub(crate) fn handle_test_action(store: &mut Store, action: StoreTestAction) {
    match action {
        StoreTestAction::CapPages { reply } => {
            send_test_reply(reply, store.cap_pages_for_test(), "cap pages");
        }
        StoreTestAction::SetMaxPageCount { pages, reply } => {
            send_test_reply(
                reply,
                store.set_max_page_count_for_test(pages),
                "set max page count",
            );
        }
        StoreTestAction::FailNextCommitWithSqliteCode { code, reply } => {
            store.fail_next_commit_with_sqlite_code(code);
            send_test_reply(reply, (), "arm sqlite commit fault");
        }
    }
}

fn send_test_reply<T>(reply: oneshot::Sender<T>, value: T, operation: &'static str) {
    if reply.send(value).is_err() {
        tracing::debug!(
            component = COMPONENT,
            event = "store_test_reply_dropped",
            operation = operation,
            message = "store test action receiver dropped"
        );
    }
}

/// Injects deterministic store failures for tests behind the test-support feature.
#[derive(Clone, Default)]
pub(crate) struct StoreTaskFaults {
    state: Arc<Mutex<FaultState>>,
}

#[derive(Default)]
struct FaultState {
    commit_remaining: BTreeMap<String, usize>,
    read_remaining: BTreeMap<String, usize>,
    commit_failures: BTreeMap<String, usize>,
    read_failures: BTreeMap<String, usize>,
}

impl StoreTaskFaults {
    pub(crate) fn fail_next_commits_for_command(&self, command_name: &str, count: usize) {
        let mut state = self.lock_state();
        set_remaining(&mut state.commit_remaining, command_name, count);
    }

    pub(crate) fn fail_next_reads_for_kind(&self, kind: &str, count: usize) {
        let mut state = self.lock_state();
        set_remaining(&mut state.read_remaining, kind, count);
    }

    pub(crate) fn commit_failure_count(&self, command_name: &str) -> usize {
        let state = self.lock_state();
        state
            .commit_failures
            .get(command_name)
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn read_failure_count(&self, kind: &str) -> usize {
        let state = self.lock_state();
        state.read_failures.get(kind).copied().unwrap_or(0)
    }

    pub(crate) fn take_commit_fault(&self, command_name: &str) -> bool {
        let mut state = self.lock_state();
        let FaultState {
            commit_remaining,
            commit_failures,
            ..
        } = &mut *state;
        take_fault(commit_remaining, commit_failures, command_name)
    }

    pub(crate) fn take_read_fault(&self, kind: &str) -> bool {
        let mut state = self.lock_state();
        let FaultState {
            read_remaining,
            read_failures,
            ..
        } = &mut *state;
        take_fault(read_remaining, read_failures, kind)
    }

    fn lock_state(&self) -> MutexGuard<'_, FaultState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn set_remaining(remaining: &mut BTreeMap<String, usize>, key: &str, count: usize) {
    if count == 0 {
        remaining.remove(key);
    } else {
        remaining.insert(key.to_string(), count);
    }
}

fn take_fault(
    remaining: &mut BTreeMap<String, usize>,
    failures: &mut BTreeMap<String, usize>,
    key: &str,
) -> bool {
    let Some(left) = remaining.get_mut(key) else {
        return false;
    };
    if *left == 0 {
        return false;
    }
    *left = left.saturating_sub(1);
    if *left == 0 {
        remaining.remove(key);
    }
    let count = failures.entry(key.to_string()).or_insert(0);
    *count = count.saturating_add(1);
    true
}
