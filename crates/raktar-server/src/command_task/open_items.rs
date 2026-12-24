//! Shared readers for open activity items of threads with runs in flight.

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, DecisionState, is_in_flight_status, is_open_item_status,
    read_activity_item_record, trim_white_space,
};
use raktar_messages::ActivityItemRecord;
use raktar_store::Store;

use super::types::{CommandPayload, CommandRequest, CommandSystemError};
use crate::logging::COMPONENT;
use crate::store_task::{StoreHandle, StoreTaskError};
use crate::thread_parts::THREAD_ROW_READ_BATCH;

const STARTUP_UNREADABLE_EVENT: &str = "startup_open_item_unreadable";
const STARTUP_UNREADABLE_MESSAGE: &str = "an activity item row could not be read at server start";
const THREAD_OPEN_ITEM_UNREADABLE_EVENT: &str = "thread_open_item_unreadable";
const THREAD_OPEN_ITEM_UNREADABLE_MESSAGE: &str =
    "an activity item row could not be read for the thread";

pub(super) fn thread_has_in_flight_run(state: &DecisionState, thread_id: &str) -> bool {
    state
        .thread_runs(thread_id)
        .iter()
        .any(|run| is_in_flight_status(&run.status))
}

pub(super) fn collect_open_items_sync(
    store: &Store,
    state: &DecisionState,
) -> Result<Vec<ActivityItemRecord>, CommandSystemError> {
    let mut items = Vec::new();
    for thread in state.threads() {
        if !thread_has_in_flight_run(state, &thread.thread_id) {
            continue;
        }
        read_thread_open_items_sync(store, &thread.thread_id, &mut items)?;
    }
    Ok(items)
}

pub(super) async fn load_delete_open_items(
    state: &DecisionState,
    store: &StoreHandle,
    request: &CommandRequest,
) -> Result<Vec<ActivityItemRecord>, StoreTaskError> {
    if !matches!(request.payload, CommandPayload::DeleteThread) {
        return Ok(Vec::new());
    }
    let thread_id = trim_white_space(&request.target);
    let active = state
        .thread(thread_id)
        .is_some_and(|thread| thread.deleted_at.is_none());
    if !active || !thread_has_in_flight_run(state, thread_id) {
        return Ok(Vec::new());
    }
    read_thread_open_items_async(store, thread_id).await
}

pub(super) async fn load_thread_open_items(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Vec<ActivityItemRecord>, StoreTaskError> {
    read_thread_open_items_async(store, thread_id).await
}

fn read_thread_open_items_sync(
    store: &Store,
    thread_id: &str,
    items: &mut Vec<ActivityItemRecord>,
) -> Result<(), CommandSystemError> {
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = batch as usize;
    let mut below_place: Option<i64> = None;
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                below_place,
                batch,
            )
            .map_err(CommandSystemError::Store)?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            append_open_item(
                &row.record_text,
                items,
                STARTUP_UNREADABLE_EVENT,
                STARTUP_UNREADABLE_MESSAGE,
            );
        }
        if row_count < batch_len {
            break;
        }
        let Some(place) = last_place else {
            break;
        };
        below_place = Some(place);
    }
    Ok(())
}

async fn read_thread_open_items_async(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Vec<ActivityItemRecord>, StoreTaskError> {
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = batch as usize;
    let mut items = Vec::new();
    let mut below_place: Option<i64> = None;
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                below_place,
                batch,
            )
            .await?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            append_open_item(
                &row.record_text,
                &mut items,
                THREAD_OPEN_ITEM_UNREADABLE_EVENT,
                THREAD_OPEN_ITEM_UNREADABLE_MESSAGE,
            );
        }
        if row_count < batch_len {
            break;
        }
        let Some(place) = last_place else {
            break;
        };
        below_place = Some(place);
    }
    Ok(items)
}

fn append_open_item(
    record_text: &str,
    items: &mut Vec<ActivityItemRecord>,
    event: &'static str,
    message: &'static str,
) {
    match read_activity_item_record(record_text) {
        Ok(item) if is_open_item_status(&item.status) => items.push(item),
        Ok(_) => {}
        Err(_) => tracing::warn!(component = COMPONENT, event = event, message = message),
    }
}
