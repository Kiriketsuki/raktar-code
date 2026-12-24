//! Thread capability report records and decisions.
//!
//! Rules: spec 05 B3, B4, B5 and B40.

use crate::run_state::{RunBuilder, decode_payload, record_stream_position, require_ids};
use crate::run_types::{RunDecision, RunReply};
use crate::text::trim_white_space;
use crate::thread::{ThreadError, require_thread, thread_stream};
use crate::{CoreError, DecisionState};
use raktar_messages::{CapabilityReport, Event, ThreadCapabilitiesRecord, ToValue, from_text};

pub const THREAD_CAPABILITIES_UPDATED_EVENT: &str = "thread.capabilities_updated";
pub const THREAD_CAPABILITIES_RECORD_KIND: &str = "thread_capabilities";

/// Command to record the reported capabilities of one thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordThreadCapabilities {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub capability_report: CapabilityReport,
}

/// Record a thread capability report when it differs from the stored report.
pub fn decide_record_thread_capabilities(
    state: &DecisionState,
    input: &RecordThreadCapabilities,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.event_id, &input.thread_id])?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    require_thread(state, &thread_id)?;
    if state.stored_thread_capability_report(&thread_id) == Some(&input.capability_report) {
        return Ok(RunDecision {
            events: Vec::new(),
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
            cancelled_action_ids: Vec::new(),
            reply: RunReply::ThreadCapabilitiesUpdated { thread_id },
        });
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let record = ThreadCapabilitiesRecord {
        thread_id: thread_id.clone(),
        capability_report: input.capability_report.clone(),
    };
    builder.emit(
        THREAD_CAPABILITIES_UPDATED_EVENT,
        &thread_id,
        None,
        record.to_value(),
    )?;
    builder.finish(RunReply::ThreadCapabilitiesUpdated { thread_id })
}

pub(crate) fn apply_thread_capabilities_event(
    mut state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let record: ThreadCapabilitiesRecord = decode_payload(event.payload.clone())?;
    if event.stream != thread_stream(&record.thread_id) {
        return Err(CoreError::Thread(ThreadError::MalformedEventPayload));
    }
    state
        .thread_capabilities
        .insert(record.thread_id, record.capability_report);
    record_stream_position(state, event)
}

/// Read one stored thread capability report record row text.
pub fn read_thread_capabilities_record(
    record_text: &str,
) -> Result<ThreadCapabilitiesRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}
