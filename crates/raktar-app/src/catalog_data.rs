//! Plain catalog and thread data of the route view.

use std::sync::Arc;

use jiff::Timestamp;
use raktar_client::CatalogPhase;

pub use crate::thread_data::{ThreadData, ThreadFailure};

/// The newest message of a person field of a catalog thread row. Spec 08 B42 and 10 B40.
pub const LAST_PERSON_MESSAGE_AT_FIELD: &str = "last_person_message_at";
pub const PROVIDER_FIELD: &str = "provider";
pub const CREATED_AT_FIELD: &str = "created_at";
pub const UPDATED_AT_FIELD: &str = "updated_at";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresentedRunRow {
    pub run_id: String,
    pub status: String,
    pub requested_at: Option<Timestamp>,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingRequestRow {
    pub request_id: String,
    pub kind: String,
    pub created_at: Option<Timestamp>,
}

/// A last visit time from the server. The outer value tells an absent field from null.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ServerVisitTime {
    #[default]
    Absent,
    Value(Option<Timestamp>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRow {
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadRow {
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub retired: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub last_person_message_at: Option<Timestamp>,
    pub provider: String,
    pub revived_at: Option<Timestamp>,
    pub presented_run: Option<PresentedRunRow>,
    pub pending_request: Option<PendingRequestRow>,
    pub last_visited_at: ServerVisitTime,
}

impl ThreadRow {
    pub fn plain(
        thread_id: impl Into<String>,
        project_id: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            thread_id: thread_id.into(),
            project_id: project_id.into(),
            title: title.into(),
            ..Self::default()
        }
    }

    /// The newest message of a person, or the creation time when the row has none.
    pub fn activity_time(&self) -> Option<Timestamp> {
        self.last_person_message_at.or(self.created_at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogData {
    pub phase: CatalogPhase,
    pub projects: Arc<Vec<ProjectRow>>,
    pub threads: Arc<Vec<ThreadRow>>,
}

impl Default for CatalogData {
    fn default() -> Self {
        Self {
            phase: CatalogPhase::Empty,
            projects: Arc::new(Vec::new()),
            threads: Arc::new(Vec::new()),
        }
    }
}

impl CatalogData {
    pub fn thread(&self, thread_id: &str) -> Option<&ThreadRow> {
        self.threads.iter().find(|row| row.thread_id == thread_id)
    }

    pub fn project(&self, project_id: &str) -> Option<&ProjectRow> {
        self.projects
            .iter()
            .find(|row| row.project_id == project_id)
    }
}
