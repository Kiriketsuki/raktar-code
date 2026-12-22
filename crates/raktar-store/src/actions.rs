use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::error::{ErrorKind, StoreError};

const ACTION_COLUMNS: &str = "action_id, command_id, thread_id, kind, request_body, status, attempt_count, available_at, owner, created_at, updated_at, completed_at, last_error";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl ActionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "running" => Some(Self::Running),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRecord {
    pub action_id: String,
    pub command_id: String,
    pub thread_id: String,
    pub kind: String,
    pub request_body: String,
    pub status: ActionStatus,
    pub attempt_count: i64,
    pub available_at: i64,
    pub owner: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub completed_at: Option<i64>,
    pub last_error: Option<String>,
}

struct RawActionRecord {
    action_id: String,
    command_id: String,
    thread_id: String,
    kind: String,
    request_body: String,
    status: String,
    attempt_count: i64,
    available_at: i64,
    owner: Option<String>,
    created_at: i64,
    updated_at: i64,
    completed_at: Option<i64>,
    last_error: Option<String>,
}

pub(crate) fn insert_actions(
    transaction: &Transaction<'_>,
    actions: &[ActionRecord],
) -> Result<Vec<ActionRecord>, StoreError> {
    let mut inserted = Vec::new();
    if actions.is_empty() {
        return Ok(inserted);
    }
    let mut insert = transaction
        .prepare(
            "INSERT INTO follow_up_actions (action_id, command_id, thread_id, kind, request_body, status, attempt_count, available_at, owner, created_at, updated_at, completed_at, last_error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) ON CONFLICT(action_id) DO NOTHING",
        )
        .map_err(StoreError::from_rusqlite)?;
    for action in actions {
        let changed = insert
            .execute(params![
                &action.action_id,
                &action.command_id,
                &action.thread_id,
                &action.kind,
                &action.request_body,
                action.status.as_str(),
                action.attempt_count,
                action.available_at,
                &action.owner,
                action.created_at,
                action.updated_at,
                &action.completed_at,
                &action.last_error,
            ])
            .map_err(StoreError::from_rusqlite)?;
        if changed > 0 {
            inserted.push(action.clone());
        }
    }
    Ok(inserted)
}

pub(crate) fn load_action(
    connection: &Connection,
    action_id: &str,
) -> Result<Option<ActionRecord>, StoreError> {
    let sql = format!("SELECT {ACTION_COLUMNS} FROM follow_up_actions WHERE action_id = ?1");
    let raw = connection
        .query_row(&sql, params![action_id], map_action_row)
        .optional()
        .map_err(StoreError::from_rusqlite)?;
    match raw {
        Some(raw) => Ok(Some(parse_action_record(raw)?)),
        None => Ok(None),
    }
}

pub(crate) fn load_actions(
    connection: &Connection,
    thread_id: Option<&str>,
) -> Result<Vec<ActionRecord>, StoreError> {
    let mut sql = format!("SELECT {ACTION_COLUMNS} FROM follow_up_actions");
    if thread_id.is_some() {
        sql.push_str(" WHERE thread_id = ?1");
    }
    sql.push_str(" ORDER BY created_at ASC, action_id ASC");
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = match thread_id {
        Some(thread_id) => statement
            .query_map(params![thread_id], map_action_row)
            .map_err(StoreError::from_rusqlite)?,
        None => statement
            .query_map([], map_action_row)
            .map_err(StoreError::from_rusqlite)?,
    };
    let mut actions = Vec::new();
    for row in rows {
        let raw = row.map_err(StoreError::from_rusqlite)?;
        actions.push(parse_action_record(raw)?);
    }
    Ok(actions)
}

pub(crate) fn update_action(
    connection: &Connection,
    action: &ActionRecord,
) -> Result<(), StoreError> {
    let changed = connection
        .execute(
            "UPDATE follow_up_actions SET command_id = ?1, thread_id = ?2, kind = ?3, request_body = ?4, status = ?5, attempt_count = ?6, available_at = ?7, owner = ?8, created_at = ?9, updated_at = ?10, completed_at = ?11, last_error = ?12 WHERE action_id = ?13",
            params![
                &action.command_id,
                &action.thread_id,
                &action.kind,
                &action.request_body,
                action.status.as_str(),
                action.attempt_count,
                action.available_at,
                &action.owner,
                action.created_at,
                action.updated_at,
                &action.completed_at,
                &action.last_error,
                &action.action_id,
            ],
        )
        .map_err(StoreError::from_rusqlite)?;
    if changed == 0 {
        return Err(StoreError::new(
            ErrorKind::Conflict,
            "action row is missing",
        ));
    }
    Ok(())
}

impl Store {
    /// Read one stored follow-up action.
    pub fn action(&self, action_id: &str) -> Result<Option<ActionRecord>, StoreError> {
        load_action(&self.connection, action_id)
    }

    /// Read all stored follow-up actions in creation order.
    pub fn actions(&self) -> Result<Vec<ActionRecord>, StoreError> {
        load_actions(&self.connection, None)
    }

    /// Read stored follow-up actions of one thread in creation order.
    pub fn actions_for_thread(&self, thread_id: &str) -> Result<Vec<ActionRecord>, StoreError> {
        load_actions(&self.connection, Some(thread_id))
    }

    /// Write all mutable fields of one follow-up action row.
    pub fn save_action(&mut self, action: &ActionRecord) -> Result<(), StoreError> {
        update_action(&self.connection, action)
    }
}

fn map_action_row(row: &Row<'_>) -> rusqlite::Result<RawActionRecord> {
    Ok(RawActionRecord {
        action_id: row.get(0)?,
        command_id: row.get(1)?,
        thread_id: row.get(2)?,
        kind: row.get(3)?,
        request_body: row.get(4)?,
        status: row.get(5)?,
        attempt_count: row.get(6)?,
        available_at: row.get(7)?,
        owner: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        completed_at: row.get(11)?,
        last_error: row.get(12)?,
    })
}

fn parse_action_record(raw: RawActionRecord) -> Result<ActionRecord, StoreError> {
    let status = ActionStatus::parse(&raw.status)
        .ok_or_else(|| StoreError::new(ErrorKind::CorruptRow, "stored action status is unknown"))?;
    Ok(ActionRecord {
        action_id: raw.action_id,
        command_id: raw.command_id,
        thread_id: raw.thread_id,
        kind: raw.kind,
        request_body: raw.request_body,
        status,
        attempt_count: raw.attempt_count,
        available_at: raw.available_at,
        owner: raw.owner,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        completed_at: raw.completed_at,
        last_error: raw.last_error,
    })
}
