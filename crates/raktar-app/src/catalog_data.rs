//! Plain catalog and thread data of the route view.

use std::sync::Arc;

use raktar_client::{CatalogPhase, ThreadPhase};

/// The newest message of a person field of a catalog thread row. Spec 08 B42 and 10 B40.
pub const LAST_PERSON_MESSAGE_AT_FIELD: &str = "last_person_message_at";
pub const CREATED_AT_FIELD: &str = "created_at";
pub const UPDATED_AT_FIELD: &str = "updated_at";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRow {
    pub project_id: String,
    pub title: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub created_at: String,
    pub last_person_message_at: Option<String>,
}

impl ThreadRow {
    /// The newest message of a person, or the creation time when the row has none.
    pub fn activity_time(&self) -> &str {
        self.last_person_message_at
            .as_deref()
            .filter(|time| !time.is_empty())
            .unwrap_or(self.created_at.as_str())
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadFailure {
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadData {
    pub thread_id: String,
    pub phase: ThreadPhase,
    pub has_projection: bool,
    pub failure: Option<ThreadFailure>,
    pub absent: bool,
    pub title: Option<String>,
}
