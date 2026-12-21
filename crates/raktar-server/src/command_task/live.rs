use raktar_messages::{Event, from_text};
use raktar_store::{StoredEvent, TargetKind};

use super::types::{CommandError, LiveEvent};

pub(super) fn live_events_for(
    target_kind: TargetKind,
    outcome_sequence: i64,
    stored_events: &[StoredEvent],
    decision_events: &[Event],
) -> Result<Vec<LiveEvent>, CommandError> {
    if target_kind == TargetKind::Thread && !stored_events.is_empty() {
        return decode_stored_events(stored_events);
    }
    assign_sequences(decision_events, outcome_sequence)
}

fn decode_stored_events(stored_events: &[StoredEvent]) -> Result<Vec<LiveEvent>, CommandError> {
    let mut live = Vec::with_capacity(stored_events.len());
    for stored in stored_events {
        let mut event: Event = from_text(&stored.payload).map_err(CommandError::Decode)?;
        event.event_sequence = u64::try_from(stored.seq).map_err(|_| CommandError::NumberRange)?;
        live.push(LiveEvent {
            sequence: stored.seq,
            event,
        });
    }
    Ok(live)
}

fn assign_sequences(
    events: &[Event],
    outcome_sequence: i64,
) -> Result<Vec<LiveEvent>, CommandError> {
    if events.is_empty() {
        return Ok(Vec::new());
    }
    let count = i64::try_from(events.len()).map_err(|_| CommandError::NumberRange)?;
    let first = outcome_sequence
        .checked_sub(count - 1)
        .ok_or(CommandError::NumberRange)?;
    let mut live = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let offset = i64::try_from(index).map_err(|_| CommandError::NumberRange)?;
        let sequence = first.checked_add(offset).ok_or(CommandError::NumberRange)?;
        let mut event = event.clone();
        event.event_sequence = u64::try_from(sequence).map_err(|_| CommandError::NumberRange)?;
        live.push(LiveEvent { sequence, event });
    }
    Ok(live)
}
