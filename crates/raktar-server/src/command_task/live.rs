use raktar_core::{
    PENDING_REQUEST_MARK_RECORD_KIND, PROJECT_RECORD_KIND, THREAD_CATALOG_RECORD_KIND,
    THREAD_RECORD_KIND,
};
use raktar_messages::{Event, ReadModelChange, from_text};
use raktar_store::{StoredEvent, TargetKind};

use super::system::CommandHandle;
use super::types::{CatalogRowHintMap, CatalogRowRef, CommandError, LiveEvent};

impl CommandHandle {
    pub(crate) fn catalog_row_hint(&self, sequence: i64) -> Option<Vec<CatalogRowRef>> {
        let map = match self.catalog_hints.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        map.get(&sequence).cloned()
    }
}

const CATALOG_HINT_LIMIT: i64 = 65_536;

pub(super) fn catalog_row_refs(changes: &[ReadModelChange]) -> Vec<CatalogRowRef> {
    let mut refs = Vec::new();
    for change in changes {
        let (kind, key) = match change {
            ReadModelChange::Put { kind, key, .. } => (kind.as_str(), key.as_str()),
            ReadModelChange::Delete { kind, key } => (kind.as_str(), key.as_str()),
        };
        let row_ref = match kind {
            PROJECT_RECORD_KIND => CatalogRowRef::Project(key.to_string()),
            THREAD_RECORD_KIND | THREAD_CATALOG_RECORD_KIND | PENDING_REQUEST_MARK_RECORD_KIND => {
                CatalogRowRef::Thread(key.to_string())
            }
            _ => continue,
        };
        if !refs.contains(&row_ref) {
            refs.push(row_ref);
        }
    }
    refs
}

pub(super) fn record_catalog_hints(
    hints: &std::sync::Mutex<CatalogRowHintMap>,
    live_events: &[LiveEvent],
    refs: &[CatalogRowRef],
) {
    let Some(last) = live_events.last() else {
        return;
    };
    let mut map = match hints.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let last_index = live_events.len().saturating_sub(1);
    for (index, live_event) in live_events.iter().enumerate() {
        let rows = if index == last_index {
            refs.to_vec()
        } else {
            Vec::new()
        };
        map.insert(live_event.sequence, rows);
    }
    let cutoff = last.sequence.saturating_sub(CATALOG_HINT_LIMIT);
    map.retain(|sequence, _| *sequence >= cutoff);
}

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
