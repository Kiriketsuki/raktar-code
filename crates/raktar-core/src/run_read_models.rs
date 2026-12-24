use crate::run_state::{decode_payload, thread_id_from_stream};
use crate::run_types::*;
use crate::thread::{
    THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_PERMISSION_MODE_SET_EVENT,
    THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, THREAD_VISITED_EVENT,
};
use crate::thread_capabilities::{
    THREAD_CAPABILITIES_RECORD_KIND, THREAD_CAPABILITIES_UPDATED_EVENT,
};
use crate::thread_catalog::{summary_change, thread_catalog_summary};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, ApprovalRequestEnd, ApprovalRequestRecord,
    AttemptRecord, MessageError, PendingRequestSummary, ReadModelChange, RunRecord,
    ThreadCapabilitiesRecord, ThreadCatalogSummary, ThreadRecord, ToValue, from_text, to_text,
};
use std::collections::BTreeSet;

const THREAD_MARK_PLACE: u64 = 0;

#[derive(Default)]
struct Touched {
    threads: BTreeSet<String>,
    capabilities: BTreeSet<String>,
    items: Vec<ActivityItemRecord>,
    runs: BTreeSet<String>,
    attempts: BTreeSet<String>,
    requests: BTreeSet<String>,
    marks: BTreeSet<String>,
}

pub(crate) fn read_model_changes(
    before: &DecisionState,
    after: &DecisionState,
    events: &[raktar_messages::Event],
) -> Result<Vec<ReadModelChange>, CoreError> {
    let touched = collect_touched(events)?;
    let mut changes = Vec::new();
    collect_thread_changes(before, after, &touched, &mut changes)?;
    collect_capability_changes(before, after, &touched, &mut changes)?;
    collect_catalog_summary_changes(before, after, &touched, &mut changes)?;
    collect_item_changes(&touched.items, &mut changes)?;
    collect_record_changes(before, after, &touched, &mut changes)?;
    collect_request_record_changes(before, after, &touched, &mut changes)?;
    collect_mark_changes(before, after, &touched, &mut changes)?;
    Ok(changes)
}

fn collect_touched(events: &[raktar_messages::Event]) -> Result<Touched, CoreError> {
    let mut touched = Touched::default();
    for event in events {
        match event.event_type.as_str() {
            THREAD_CREATED_EVENT
            | THREAD_RENAMED_EVENT
            | THREAD_PERMISSION_MODE_SET_EVENT
            | THREAD_RETIRED_EVENT
            | THREAD_DELETED_EVENT
            | THREAD_REACTIVATED_EVENT
            | THREAD_VISITED_EVENT => {
                let record: ThreadRecord = decode_payload(event.payload.clone())?;
                touched.threads.insert(record.thread_id);
            }
            THREAD_CAPABILITIES_UPDATED_EVENT => {
                let record: ThreadCapabilitiesRecord = decode_payload(event.payload.clone())?;
                touched.capabilities.insert(record.thread_id);
            }
            crate::thread::ACTIVITY_ITEM_CHANGED_EVENT => {
                let payload: ActivityItemChanged = decode_payload(event.payload.clone())?;
                touched.items.push(payload.item);
            }
            RUN_CREATED_EVENT | RUN_UPDATED_EVENT => {
                let record: RunRecord = decode_payload(event.payload.clone())?;
                touched.threads.insert(record.thread_id.clone());
                touched.runs.insert(record.run_id);
            }
            ATTEMPT_CREATED_EVENT | ATTEMPT_UPDATED_EVENT => {
                let record: AttemptRecord = decode_payload(event.payload.clone())?;
                touched.attempts.insert(record.attempt_id);
            }
            APPROVAL_REQUEST_PENDING_EVENT => {
                let record: ApprovalRequestRecord = decode_payload(event.payload.clone())?;
                let thread_id = thread_id_from_stream(&event.stream)?;
                touched.requests.insert(record.request_id);
                touched.marks.insert(thread_id.to_string());
            }
            APPROVAL_REQUEST_ENDED_EVENT => {
                let record: ApprovalRequestEnd = decode_payload(event.payload.clone())?;
                let thread_id = thread_id_from_stream(&event.stream)?;
                touched.requests.insert(record.request_id);
                touched.marks.insert(thread_id.to_string());
            }
            other => return Err(CoreError::UnknownEventType(other.to_string())),
        }
    }
    Ok(touched)
}

fn collect_thread_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for thread_id in &touched.threads {
        if before.thread(thread_id) == after.thread(thread_id) {
            continue;
        }
        if let Some(record) = after.thread(thread_id) {
            let text = encode_record(record)?;
            changes.push(put_change(THREAD_RECORD_KIND, thread_id, text, None, None));
        }
    }
    Ok(())
}

fn collect_capability_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for thread_id in &touched.capabilities {
        let old = before.stored_thread_capability_report(thread_id);
        let new = after.stored_thread_capability_report(thread_id);
        if old == new {
            continue;
        }
        if let Some(report) = new {
            let record = ThreadCapabilitiesRecord {
                thread_id: thread_id.clone(),
                capability_report: report.clone(),
            };
            let text = encode_record(&record)?;
            changes.push(put_change(
                THREAD_CAPABILITIES_RECORD_KIND,
                thread_id,
                text,
                Some(thread_id),
                None,
            ));
        }
    }
    Ok(())
}

fn collect_item_changes(
    items: &[ActivityItemRecord],
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for record in items {
        changes.push(put_change(
            ACTIVITY_ITEM_RECORD_KIND,
            &record.item_id,
            encode_record(record)?,
            Some(&record.thread_id),
            Some(record.ordinal),
        ));
    }
    Ok(())
}

fn collect_catalog_summary_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for thread_id in &touched.threads {
        let old = before
            .thread(thread_id)
            .map(|_| thread_catalog_summary(before, thread_id));
        let new = after
            .thread(thread_id)
            .map(|_| thread_catalog_summary(after, thread_id));
        if old == new {
            continue;
        }
        if let Some(summary) = new {
            changes.push(summary_change(thread_id, &summary)?);
        }
    }
    Ok(())
}

fn push_run_change(
    before: &DecisionState,
    after: &DecisionState,
    run_id: &str,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    if before.run(run_id) != after.run(run_id)
        && let Some(record) = after.run(run_id)
    {
        changes.push(put_change(
            RUN_RECORD_KIND,
            run_id,
            encode_record(record)?,
            Some(&record.thread_id),
            Some(record.ordinal),
        ));
    }
    Ok(())
}

fn push_attempt_change(
    before: &DecisionState,
    after: &DecisionState,
    attempt_id: &str,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    if before.attempt(attempt_id) != after.attempt(attempt_id)
        && let Some(record) = after.attempt(attempt_id)
    {
        let thread_id = after
            .run(&record.run_id)
            .map(|run| run.thread_id.clone())
            .ok_or(CoreError::Run(RunError::RunNotFound))?;
        changes.push(put_change(
            ATTEMPT_RECORD_KIND,
            attempt_id,
            encode_record(record)?,
            Some(&thread_id),
            Some(record.ordinal),
        ));
    }
    Ok(())
}

fn collect_record_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for run_id in &touched.runs {
        push_run_change(before, after, run_id, changes)?;
    }
    for attempt_id in &touched.attempts {
        push_attempt_change(before, after, attempt_id, changes)?;
    }
    Ok(())
}

fn collect_request_record_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for request_id in &touched.requests {
        let old = before
            .approval_request(request_id)
            .map(|request| &request.record);
        let new = after.approval_request(request_id);
        if old == new.map(|request| &request.record) {
            continue;
        }
        if let Some(request) = new {
            changes.push(put_change(
                APPROVAL_REQUEST_RECORD_KIND,
                request_id,
                encode_record(&request.record)?,
                Some(&request.thread_id),
                request
                    .place
                    .or_else(|| request.row.as_ref().map(|row| row.ordinal)),
            ));
        }
    }
    Ok(())
}

fn collect_mark_changes(
    before: &DecisionState,
    after: &DecisionState,
    touched: &Touched,
    changes: &mut Vec<ReadModelChange>,
) -> Result<(), CoreError> {
    for thread_id in &touched.marks {
        let old = before.pending_request_mark(thread_id);
        let new = after.pending_request_mark(thread_id);
        if old == new {
            continue;
        }
        match new {
            Some(summary) => {
                let text = encode_record(&summary)?;
                changes.push(put_change(
                    PENDING_REQUEST_MARK_RECORD_KIND,
                    thread_id,
                    text,
                    Some(thread_id),
                    Some(THREAD_MARK_PLACE),
                ));
            }
            None => changes.push(ReadModelChange::Delete {
                kind: PENDING_REQUEST_MARK_RECORD_KIND.to_string(),
                key: thread_id.clone(),
            }),
        }
    }
    Ok(())
}

fn put_change(
    kind: &str,
    key: &str,
    record_text: String,
    thread_id: Option<&str>,
    place: Option<u64>,
) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text,
        thread_id: thread_id.map(str::to_string),
        place,
    }
}

fn encode_record<T: ToValue>(value: &T) -> Result<String, CoreError> {
    to_text(value).map_err(|error| CoreError::Message(MessageError::Write(error)))
}

pub fn read_run_record(record_text: &str) -> Result<RunRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub fn read_attempt_record(record_text: &str) -> Result<AttemptRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub fn read_activity_item_record(record_text: &str) -> Result<ActivityItemRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub fn read_pending_request_mark(record_text: &str) -> Result<PendingRequestSummary, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub fn read_approval_request_record(record_text: &str) -> Result<ApprovalRequestRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

pub fn read_thread_catalog_summary(record_text: &str) -> Result<ThreadCatalogSummary, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}
