//! Record persistence, cache tracking, and error logging for the ready check.

use std::sync::{Arc, Mutex, MutexGuard};

use raktar_core::{
    LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND, ProviderCheckResult, RecordProviderCheck,
    check_cache_lifetime_ms, decode_stored_provider_record,
};
use raktar_messages::{ProviderRecord, ProviderStatus};
use tokio::time::Instant;
use uuid::Uuid;

use super::{CheckKind, ReadyCheckStatus, ReadyState};
use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::timestamp::ServerTime;

const CLOCK_ERROR_EVENT: &str = "provider_check_clock_error";
const COMMIT_ERROR_EVENT: &str = "provider_check_commit_failed";
const READ_ERROR_EVENT: &str = "provider_check_read_failed";
const TASK_ERROR_EVENT: &str = "provider_check_task_failed";

pub(super) async fn load_start_record(
    state: &mut ReadyState,
    commands: &CommandHandle,
    store: &StoreHandle,
    write_checking: bool,
) {
    if store.settings_file_rejected() {
        return;
    }
    let row = match store
        .read_model_row(PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(row) => row,
        Err(error) => {
            log_read_error(error.tag());
            return;
        }
    };
    let existing = row.and_then(|text| decode_stored_provider_record(&text).ok());
    match existing {
        Some(record) => state.last_record = Some(record),
        None if write_checking => {
            let _ = commit_checking(state, commands).await;
        }
        None => {}
    }
}

pub(super) async fn commit_checking(
    state: &mut ReadyState,
    commands: &CommandHandle,
) -> Option<ProviderRecord> {
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return None;
        }
    };
    let input = record_input_for(LOCAL_PROVIDER_ID, &time, ProviderCheckResult::Checking);
    match commands.record_provider_check(input).await {
        Ok(record) => {
            state.last_record = Some(record.clone());
            Some(record)
        }
        Err(error) => {
            log_commit_error(error.tag());
            None
        }
    }
}

pub(super) async fn commit_disabled(state: &mut ReadyState, commands: &CommandHandle) {
    if state
        .last_record
        .as_ref()
        .is_some_and(|record| record.status == ProviderStatus::Disabled)
    {
        return;
    }
    let time = match state.config.clock.now() {
        Ok(time) => time,
        Err(error) => {
            log_clock_error(error.tag());
            return;
        }
    };
    let result = ProviderCheckResult::Disabled;
    let _ = commit_record(state, commands, &time, &result).await;
}

pub(super) fn cache_is_fresh(state: &ReadyState) -> bool {
    let Some(expires_at) = state.cache_expires_at_ms else {
        return false;
    };
    match state.config.clock.now() {
        Ok(now) => now.unix_millis < expires_at,
        Err(_) => false,
    }
}

pub(super) fn suppress_periodic_failure(
    state: &mut ReadyState,
    result: &ProviderCheckResult,
    kind: CheckKind,
) -> bool {
    if kind != CheckKind::Periodic || !is_detection_failure(result) {
        return false;
    }
    let was_ready = state
        .last_record
        .as_ref()
        .is_some_and(|record| record.status == ProviderStatus::Ready);
    if !was_ready || state.consecutive_periodic_failures > 0 {
        return false;
    }
    state.consecutive_periodic_failures = 1;
    state.cache_expires_at_ms = None;
    state.retry_at = Some(Instant::now() + state.config.periodic_retry_interval);
    update_status(&state.status, |status| {
        status.consecutive_periodic_failures = 1;
        status.cache_expires_at_ms = None;
    });
    true
}

pub(super) async fn commit_result_for_check(
    state: &mut ReadyState,
    commands: &CommandHandle,
    token: u64,
    time: &ServerTime,
    result: &ProviderCheckResult,
) {
    if state.check_token != token {
        return;
    }
    let _ = commit_record(state, commands, time, result).await;
}

pub(super) async fn commit_record(
    state: &mut ReadyState,
    commands: &CommandHandle,
    time: &ServerTime,
    result: &ProviderCheckResult,
) -> bool {
    let input = record_input_for(LOCAL_PROVIDER_ID, time, result.clone());
    match commands.record_provider_check(input).await {
        Ok(record) => {
            state.last_record = Some(record);
            state.retry_at = None;
            state.consecutive_periodic_failures = 0;
            update_cache(state, result, time.unix_millis);
            true
        }
        Err(error) => {
            log_commit_error(error.tag());
            false
        }
    }
}

pub(super) fn update_status(
    status: &Arc<Mutex<ReadyCheckStatus>>,
    change: impl FnOnce(&mut ReadyCheckStatus),
) {
    let mut guard = lock_status(status);
    change(&mut guard);
}

pub(super) fn lock_status(
    status: &Arc<Mutex<ReadyCheckStatus>>,
) -> MutexGuard<'_, ReadyCheckStatus> {
    match status.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(super) fn log_clock_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = CLOCK_ERROR_EVENT,
        error_tag = tag,
        message = "server clock failed during the provider ready check"
    );
}

pub(super) fn log_commit_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = COMMIT_ERROR_EVENT,
        error_tag = tag,
        message = "provider record commit failed"
    );
}

pub(super) fn log_read_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = READ_ERROR_EVENT,
        error_tag = tag,
        message = "provider settings read failed"
    );
}

pub(super) fn log_task_error() {
    tracing::warn!(
        component = COMPONENT,
        event = TASK_ERROR_EVENT,
        message = "provider ready check task failed"
    );
}

pub(super) fn record_input_for(
    provider_id: &str,
    time: &ServerTime,
    result: ProviderCheckResult,
) -> RecordProviderCheck {
    RecordProviderCheck {
        command_id: Uuid::new_v4().to_string(),
        event_id: Uuid::new_v4().to_string(),
        stream: String::new(),
        occurred_at: time.timestamp.clone(),
        provider_id: provider_id.to_string(),
        checked_at: time.timestamp.clone(),
        result,
    }
}

fn is_detection_failure(result: &ProviderCheckResult) -> bool {
    matches!(
        result,
        ProviderCheckResult::NotFound | ProviderCheckResult::DetectionError { .. }
    )
}

fn update_cache(state: &mut ReadyState, result: &ProviderCheckResult, now_ms: i64) {
    let lifetime = check_cache_lifetime_ms(result, state.cache_lifetime_ms);
    if lifetime > 0 {
        state.cache_lifetime_ms = lifetime;
        state.cache_expires_at_ms = Some(now_ms.saturating_add(lifetime));
    } else {
        state.cache_lifetime_ms = 0;
        state.cache_expires_at_ms = None;
    }
    let expires_at = state.cache_expires_at_ms;
    let lifetime_value = state.cache_lifetime_ms;
    update_status(&state.status, |status| {
        status.last_check_finished_ms = Some(now_ms);
        status.consecutive_periodic_failures = 0;
        status.cache_expires_at_ms = expires_at;
        status.cache_lifetime_ms = lifetime_value;
    });
}
