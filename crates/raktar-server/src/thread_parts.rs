//! Read functions for one thread projection and its history pages. Issue #176 interface.

use raktar_core::{THREAD_RECORD_KIND, ThreadRecord, read_thread_record};
use serde::{Deserialize, Serialize};

use crate::store_task::{StoreHandle, StoreTaskError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadPartsError {
    Store(StoreTaskError),
    Decode,
    UnknownThread,
    InvalidPageToken,
}

impl ThreadPartsError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Decode => "thread-parts-decode-failed",
            Self::UnknownThread => "unknown-thread",
            Self::InvalidPageToken => "invalid-cursor",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(error) => error.message(),
            Self::Decode => "stored thread part could not be decoded",
            Self::UnknownThread => "the thread was not found",
            Self::InvalidPageToken => "the older page token is not valid",
        }
    }
}

/// Opaque thread history page token owned by this lane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PageToken(String);

impl PageToken {
    pub fn from_ordinal(ordinal: u64) -> Self {
        Self(ordinal.to_string())
    }

    pub fn from_text(text: &str) -> Result<Self, ThreadPartsError> {
        if !text.bytes().all(|byte| byte.is_ascii_digit()) || text.is_empty() {
            return Err(ThreadPartsError::InvalidPageToken);
        }
        text.parse::<u64>()
            .map_err(|_| ThreadPartsError::InvalidPageToken)?;
        Ok(Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    fn ordinal(&self) -> Result<u64, ThreadPartsError> {
        self.0
            .parse::<u64>()
            .map_err(|_| ThreadPartsError::InvalidPageToken)
    }
}

/// Plain record of one thread run with its attempts. Later engine issues fill it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunProjection {
    pub run_id: String,
    pub thread_id: String,
    pub ordinal: u64,
    pub user_message_id: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_attempt: Option<String>,
    pub provider: String,
    pub model: String,
    pub requested_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    pub attempts: Vec<AttemptProjection>,
}

/// Plain record of one run attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptProjection {
    pub attempt_id: String,
    pub run_id: String,
    pub ordinal: u64,
    pub status: String,
    pub reason: String,
    pub provider_conversation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
}

/// Plain record of one pending approval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestProjection {
    pub request_id: String,
    pub thread_id: String,
    pub turn_step_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_turn_id: Option<String>,
    pub kind: String,
    pub status: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
}

/// Plain record of one timeline activity item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityItemProjection {
    pub item_id: String,
    pub thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub ordinal: u64,
    #[serde(rename = "type")]
    pub item_type: String,
    pub status: String,
    pub body: serde_json::Value,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadProjection {
    pub thread: ThreadRecord,
    pub runs: Vec<RunProjection>,
    pub pending_requests: Vec<RequestProjection>,
    pub items: Vec<ActivityItemProjection>,
    pub has_older_items: bool,
    pub older_page_token: Option<PageToken>,
    pub position: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub items: Vec<ActivityItemProjection>,
    pub has_older_items: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub older_page_token: Option<PageToken>,
}

/// Read the newest projection of one active or retired thread. None when unknown or deleted.
pub async fn thread_projection(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Option<ThreadProjection>, ThreadPartsError> {
    let snapshot = store
        .read_model_snapshot(&[THREAD_RECORD_KIND])
        .await
        .map_err(ThreadPartsError::Store)?;
    let Some(row) = snapshot
        .rows
        .iter()
        .find(|row| row.kind == THREAD_RECORD_KIND && row.key == thread_id)
    else {
        return Ok(None);
    };
    let thread = read_thread_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
    if thread.deleted_at.is_some() {
        return Ok(None);
    }
    let position = u64::try_from(snapshot.position).map_err(|_| ThreadPartsError::Decode)?;
    Ok(Some(ThreadProjection {
        thread,
        runs: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: false,
        older_page_token: None,
        position,
    }))
}

/// Read one older page of thread history items. Spec 02 B36.
pub async fn thread_history_page(
    store: &StoreHandle,
    thread_id: &str,
    before: &PageToken,
    _limit: u32,
) -> Result<HistoryPage, ThreadPartsError> {
    before.ordinal()?;
    let snapshot = store
        .read_model_snapshot(&[THREAD_RECORD_KIND])
        .await
        .map_err(ThreadPartsError::Store)?;
    let Some(row) = snapshot
        .rows
        .iter()
        .find(|row| row.kind == THREAD_RECORD_KIND && row.key == thread_id)
    else {
        return Err(ThreadPartsError::UnknownThread);
    };
    let thread = read_thread_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
    if thread.deleted_at.is_some() {
        return Err(ThreadPartsError::UnknownThread);
    }
    Ok(HistoryPage {
        items: Vec::new(),
        has_older_items: false,
        older_page_token: None,
    })
}
