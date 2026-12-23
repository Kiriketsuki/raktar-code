use rusqlite::types::Value;
use rusqlite::{Connection, Row, Transaction, params, params_from_iter};

use crate::Store;
use crate::error::StoreError;
use crate::types::{CommitRequest, EventFilter, StoredEvent, StreamPosition};

pub(crate) const EVENT_COLUMNS: &str = "seq, event_id, command_id, stream, stream_position, \"type\", occurred_at, run_id, turn_step_id, payload, schema_version";

impl Store {
    /// Read events in ascending sequence order.
    pub fn read_events(&self, filter: &EventFilter) -> Result<Vec<StoredEvent>, StoreError> {
        read_events_on(&self.connection, filter, None)
    }

    /// Read events in ascending sequence order, leaving out one event type.
    pub fn read_events_excluding_type(
        &self,
        filter: &EventFilter,
        excluded_type: &str,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        read_events_on(&self.connection, filter, Some(excluded_type))
    }

    /// Highest stream position in each stream among events of one type.
    pub fn read_max_stream_positions(
        &self,
        event_type: &str,
    ) -> Result<Vec<StreamPosition>, StoreError> {
        read_max_stream_positions_on(&self.connection, event_type)
    }
    /// Latest event sequence for the environment. Zero on an empty log.
    pub fn latest_sequence(&self) -> Result<i64, StoreError> {
        latest_sequence_on(&self.connection)
    }
    /// Latest event sequence for one event stream. Zero when the stream has no event.
    pub fn latest_stream_sequence(&self, stream: &str) -> Result<i64, StoreError> {
        latest_stream_sequence_on(&self.connection, stream)
    }
}

fn read_events_on(
    connection: &Connection,
    filter: &EventFilter,
    excluded_type: Option<&str>,
) -> Result<Vec<StoredEvent>, StoreError> {
    let mut sql = format!("SELECT {EVENT_COLUMNS} FROM events WHERE seq > ?");
    let mut values = vec![Value::Integer(filter.start)];
    if let Some(end) = filter.end {
        sql.push_str(" AND seq <= ?");
        values.push(Value::Integer(end));
    }
    if let Some(stream) = &filter.stream {
        sql.push_str(" AND stream = ?");
        values.push(Value::Text(stream.clone()));
    }
    if let Some(event_type) = &filter.event_type {
        sql.push_str(" AND \"type\" = ?");
        values.push(Value::Text(event_type.clone()));
    }
    if let Some(command_id) = &filter.command_id {
        sql.push_str(" AND command_id = ?");
        values.push(Value::Text(command_id.clone()));
    }
    if let Some(excluded) = excluded_type {
        sql.push_str(" AND \"type\" <> ?");
        values.push(Value::Text(excluded.to_string()));
    }
    sql.push_str(" ORDER BY seq ASC");
    if let Some(limit) = filter.limit {
        sql.push_str(" LIMIT ?");
        values.push(Value::Integer(i64::from(limit)));
    }
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params_from_iter(values.iter()), map_event_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(events)
}

fn read_max_stream_positions_on(
    connection: &Connection,
    event_type: &str,
) -> Result<Vec<StreamPosition>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT stream, MAX(stream_position) FROM events WHERE \"type\" = ?1 GROUP BY stream ORDER BY stream ASC",
        )
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![event_type], map_stream_position_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut positions = Vec::new();
    for row in rows {
        positions.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(positions)
}

pub(crate) fn insert_events(
    transaction: &Transaction<'_>,
    request: &CommitRequest,
) -> Result<Vec<StoredEvent>, StoreError> {
    let mut stored_events = Vec::with_capacity(request.events.len());
    let mut insert_event = transaction
        .prepare(
            "INSERT INTO events (event_id, command_id, stream, stream_position, \"type\", occurred_at, run_id, turn_step_id, payload, schema_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .map_err(StoreError::from_rusqlite)?;
    for new_event in &request.events {
        insert_event
            .execute(params![
                &new_event.event_id,
                &request.command_id,
                &new_event.stream,
                new_event.stream_position,
                &new_event.event_type,
                new_event.occurred_at,
                &new_event.run_id,
                &new_event.turn_step_id,
                &new_event.payload,
                new_event.schema_version,
            ])
            .map_err(StoreError::from_rusqlite)?;
        stored_events.push(StoredEvent {
            seq: transaction.last_insert_rowid(),
            event_id: new_event.event_id.clone(),
            command_id: Some(request.command_id.clone()),
            stream: new_event.stream.clone(),
            stream_position: new_event.stream_position,
            event_type: new_event.event_type.clone(),
            occurred_at: new_event.occurred_at,
            run_id: new_event.run_id.clone(),
            turn_step_id: new_event.turn_step_id.clone(),
            payload: new_event.payload.clone(),
            schema_version: new_event.schema_version,
        });
    }
    Ok(stored_events)
}

pub(crate) fn latest_sequence_on(connection: &Connection) -> Result<i64, StoreError> {
    connection
        .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
            row.get(0)
        })
        .map_err(StoreError::from_rusqlite)
}

pub(crate) fn latest_stream_sequence_on(
    connection: &Connection,
    stream: &str,
) -> Result<i64, StoreError> {
    connection
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM events WHERE stream = ?1",
            params![stream],
            |row| row.get(0),
        )
        .map_err(StoreError::from_rusqlite)
}

fn map_event_row(row: &Row<'_>) -> rusqlite::Result<StoredEvent> {
    Ok(StoredEvent {
        seq: row.get(0)?,
        event_id: row.get(1)?,
        command_id: row.get(2)?,
        stream: row.get(3)?,
        stream_position: row.get(4)?,
        event_type: row.get(5)?,
        occurred_at: row.get(6)?,
        run_id: row.get(7)?,
        turn_step_id: row.get(8)?,
        payload: row.get(9)?,
        schema_version: row.get(10)?,
    })
}

fn map_stream_position_row(row: &Row<'_>) -> rusqlite::Result<StreamPosition> {
    let stream: String = row.get(0)?;
    let stored_position: i64 = row.get(1)?;
    let stream_position = u64::try_from(stored_position)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, stored_position))?;
    Ok(StreamPosition {
        stream,
        stream_position,
    })
}

pub(crate) fn load_events_by_command(
    connection: &Connection,
    command_id: &str,
) -> Result<Vec<StoredEvent>, StoreError> {
    let sql = format!("SELECT {EVENT_COLUMNS} FROM events WHERE command_id = ?1 ORDER BY seq ASC");
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![command_id], map_event_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(events)
}
