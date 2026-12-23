use crate::run_state::presented_run;
use crate::run_types::{MESSAGE_MAKER_USER, THREAD_CATALOG_RECORD_KIND};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    MessageError, PresentedRunSummary, ReadModelChange, RunRecord, ThreadCatalogSummary, ToValue,
    to_text,
};

const THREAD_CATALOG_PLACE: u64 = 0;

pub fn thread_catalog_summary(state: &DecisionState, thread_id: &str) -> ThreadCatalogSummary {
    ThreadCatalogSummary {
        last_person_message_at: last_person_message_at(state, thread_id),
        presented_run: presented_run_summary(state, thread_id),
        revived_at: state.revived_at(thread_id).map(str::to_string),
    }
}

pub fn thread_catalog_changes(state: &DecisionState) -> Result<Vec<ReadModelChange>, CoreError> {
    let mut changes = Vec::new();
    for thread in state.threads() {
        let summary = thread_catalog_summary(state, &thread.thread_id);
        changes.push(summary_change(&thread.thread_id, &summary)?);
    }
    Ok(changes)
}

pub(crate) fn summary_change(
    thread_id: &str,
    summary: &ThreadCatalogSummary,
) -> Result<ReadModelChange, CoreError> {
    let record_text =
        to_text(summary).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    Ok(ReadModelChange::Put {
        kind: THREAD_CATALOG_RECORD_KIND.to_string(),
        key: thread_id.to_string(),
        record_text,
        thread_id: Some(thread_id.to_string()),
        place: Some(THREAD_CATALOG_PLACE),
    })
}

fn last_person_message_at(state: &DecisionState, thread_id: &str) -> Option<String> {
    state
        .thread_runs(thread_id)
        .into_iter()
        .filter_map(person_message_time)
        .max()
}

fn person_message_time(run: &RunRecord) -> Option<String> {
    match &run.queued_message {
        Some(message) if message.maker == MESSAGE_MAKER_USER => Some(message.created_at.clone()),
        Some(_) => None,
        None => Some(run.requested_at.clone()),
    }
}

fn presented_run_summary(state: &DecisionState, thread_id: &str) -> Option<PresentedRunSummary> {
    let runs: Vec<RunRecord> = state.thread_runs(thread_id).into_iter().cloned().collect();
    presented_run(&runs).map(|run| PresentedRunSummary {
        run_id: run.run_id.clone(),
        status: run.status.clone(),
        requested_at: run.requested_at.clone(),
        started_at: run.started_at.clone(),
        completed_at: run.completed_at.clone(),
    })
}
