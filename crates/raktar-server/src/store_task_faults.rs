use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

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
