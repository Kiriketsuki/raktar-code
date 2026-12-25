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
    if map
        .first_key_value()
        .is_some_and(|(first, _)| *first < cutoff)
    {
        *map = map.split_off(&cutoff);
    }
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use raktar_messages::{Event, Value};

    use super::{CATALOG_HINT_LIMIT, record_catalog_hints};
    use crate::command_task::types::{CatalogRowHintMap, CatalogRowRef, LiveEvent};

    const OLD_OFFSET: i64 = 2;
    const NEW_SEQUENCE: i64 = CATALOG_HINT_LIMIT + OLD_OFFSET;

    fn live_event(sequence: i64) -> LiveEvent {
        LiveEvent {
            sequence,
            event: Event {
                event_sequence: u64::try_from(sequence).expect("sequence"),
                event_id: format!("event-{sequence}"),
                command_id: None,
                stream: "thread:thread-1".to_string(),
                stream_position: 1,
                event_type: "thread.renamed".to_string(),
                occurred_at: "2027-01-01T00:00:00Z".to_string(),
                run_id: None,
                turn_step_id: None,
                payload: Value::Record(Vec::new()),
            },
        }
    }

    #[test]
    fn task_515_record_catalog_hints_cuts_below_cutoff_with_split_off() {
        let hints = Mutex::new(CatalogRowHintMap::new());
        let row = vec![CatalogRowRef::Thread("thread-1".to_string())];
        record_catalog_hints(&hints, &[live_event(1)], &row);
        record_catalog_hints(&hints, &[live_event(OLD_OFFSET)], &row);
        record_catalog_hints(
            &hints,
            &[live_event(NEW_SEQUENCE - 1), live_event(NEW_SEQUENCE)],
            &row,
        );
        let map = hints.lock().expect("lock hints");
        assert!(!map.contains_key(&1));
        assert_eq!(map.get(&OLD_OFFSET), Some(&row));
        assert_eq!(map.get(&(NEW_SEQUENCE - 1)), Some(&Vec::new()));
        assert_eq!(map.get(&NEW_SEQUENCE), Some(&row));
        assert_eq!(map.len(), 3);
    }

    #[test]
    fn task_515_record_catalog_hints_keeps_all_entries_within_limit() {
        let hints = Mutex::new(CatalogRowHintMap::new());
        let row = vec![CatalogRowRef::Project("project-1".to_string())];
        record_catalog_hints(&hints, &[live_event(1)], &row);
        record_catalog_hints(&hints, &[live_event(CATALOG_HINT_LIMIT)], &row);
        let map = hints.lock().expect("lock hints");
        assert_eq!(map.get(&1), Some(&row));
        assert_eq!(map.get(&CATALOG_HINT_LIMIT), Some(&row));
        assert_eq!(map.len(), 2);
    }
}
