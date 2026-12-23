//! Pure home route state and project pick of spec 08 B41 to B45 and E16.

use raktar_client::CatalogPhase;

use crate::catalog_data::{CatalogData, ProjectRow, ThreadRow};

const FIRST_REQUEST_ID: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeProjectPick {
    pub project_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeContent {
    Loading,
    Empty,
    Opening,
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeDraftRequest {
    pub request_id: u64,
    pub project_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeDraftCompletion {
    OpenDraft(String),
    Failed,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeState {
    pending: Option<HomeDraftRequest>,
    failure: Option<String>,
    next_request_id: u64,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            pending: None,
            failure: None,
            next_request_id: FIRST_REQUEST_ID,
        }
    }
}

impl HomeState {
    pub fn content(&self, catalog: &CatalogData) -> HomeContent {
        if catalog.phase != CatalogPhase::Live {
            return HomeContent::Loading;
        }
        if catalog.projects.is_empty() {
            return HomeContent::Empty;
        }
        match &self.failure {
            Some(message) => HomeContent::Error {
                message: message.clone(),
            },
            None => HomeContent::Opening,
        }
    }

    pub fn pending_request(&self) -> Option<&HomeDraftRequest> {
        self.pending.as_ref()
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn begin(self, catalog: &CatalogData) -> (Self, Option<HomeDraftRequest>) {
        if self.pending.is_some()
            || self.failure.is_some()
            || self.content(catalog) != HomeContent::Opening
        {
            return (self, None);
        }
        let Some(pick) = pick_project(catalog) else {
            return (self, None);
        };
        let request_id = self.next_request_id.max(FIRST_REQUEST_ID);
        let request = HomeDraftRequest {
            request_id,
            project_id: pick.project_id,
        };
        let next = Self {
            pending: Some(request.clone()),
            failure: None,
            next_request_id: request_id.saturating_add(1),
        };
        (next, Some(request))
    }

    pub fn retry(self, catalog: &CatalogData) -> (Self, Option<HomeDraftRequest>) {
        let cleared = Self {
            pending: None,
            failure: None,
            next_request_id: self.next_request_id,
        };
        cleared.begin(catalog)
    }

    pub fn complete(
        self,
        request_id: u64,
        result: Result<String, String>,
    ) -> (Self, HomeDraftCompletion) {
        let matches = self
            .pending
            .as_ref()
            .is_some_and(|request| request.request_id == request_id);
        if !matches {
            return (self, HomeDraftCompletion::Ignored);
        }
        let next = Self {
            pending: None,
            failure: result.as_ref().err().cloned(),
            next_request_id: self.next_request_id,
        };
        match result {
            Ok(draft_id) => (next, HomeDraftCompletion::OpenDraft(draft_id)),
            Err(_) => (next, HomeDraftCompletion::Failed),
        }
    }

    pub fn reset(&self) -> Self {
        Self {
            pending: None,
            failure: None,
            next_request_id: self.next_request_id,
        }
    }
}

/// Pick the project with the newest activity of spec 08 B42.
/// Slice 1 has one environment, so the environment id is equal for every project.
pub fn pick_project(catalog: &CatalogData) -> Option<HomeProjectPick> {
    let mut candidates: Vec<(&str, &str, &str)> = catalog
        .projects
        .iter()
        .map(|project| {
            (
                project_activity_time(catalog, project),
                project.title.as_str(),
                project.project_id.as_str(),
            )
        })
        .collect();
    candidates.sort_by(|left, right| {
        right
            .0
            .cmp(left.0)
            .then_with(|| left.1.cmp(right.1))
            .then_with(|| left.2.cmp(right.2))
    });
    candidates
        .first()
        .map(|(_, _, project_id)| HomeProjectPick {
            project_id: (*project_id).to_string(),
        })
}

fn project_activity_time<'a>(catalog: &'a CatalogData, project: &'a ProjectRow) -> &'a str {
    catalog
        .threads
        .iter()
        .filter(|thread| thread.project_id == project.project_id)
        .map(ThreadRow::activity_time)
        .max()
        .unwrap_or(project.updated_at.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn project(id: &str, title: &str, updated_at: &str) -> ProjectRow {
        ProjectRow {
            project_id: id.to_string(),
            title: title.to_string(),
            updated_at: updated_at.to_string(),
        }
    }

    fn thread(
        id: &str,
        project_id: &str,
        created_at: &str,
        last_person_message_at: Option<&str>,
    ) -> ThreadRow {
        ThreadRow {
            thread_id: id.to_string(),
            project_id: project_id.to_string(),
            title: id.to_string(),
            created_at: created_at.to_string(),
            last_person_message_at: last_person_message_at.map(str::to_string),
        }
    }

    fn catalog(
        phase: CatalogPhase,
        projects: Vec<ProjectRow>,
        threads: Vec<ThreadRow>,
    ) -> CatalogData {
        CatalogData {
            phase,
            projects: Arc::new(projects),
            threads: Arc::new(threads),
        }
    }

    fn pick(catalog: &CatalogData) -> Option<String> {
        pick_project(catalog).map(|pick| pick.project_id)
    }

    #[test]
    fn b42_b40_a22_pick_project_uses_newest_person_message_then_creation_time() {
        let projects = vec![
            project("p", "P", "2027-01-01T00:00:00Z"),
            project("q", "Q", "2027-01-01T00:00:00Z"),
            project("r", "R", "2027-01-01T00:00:00Z"),
        ];
        let threads = vec![
            thread("p1", "p", "2027-01-01T00:00:00Z", None),
            thread(
                "p2",
                "p",
                "2027-01-02T00:00:00Z",
                Some("2027-01-04T00:00:00Z"),
            ),
            thread(
                "q1",
                "q",
                "2027-01-03T00:00:00Z",
                Some("2027-01-03T00:00:00Z"),
            ),
        ];
        let data = catalog(CatalogPhase::Live, projects.clone(), threads);
        assert_eq!(pick(&data).as_deref(), Some("p"));
        let mut projects = projects;
        if let Some(r) = projects
            .iter_mut()
            .find(|project| project.project_id == "r")
        {
            r.updated_at = "2027-01-05T00:00:00Z".to_string();
        }
        let data = catalog(CatalogPhase::Live, projects, Vec::new());
        assert_eq!(pick(&data).as_deref(), Some("r"));
    }

    #[test]
    fn b42_retired_thread_counts_and_equal_times_sort_by_title_then_id() {
        let projects = vec![
            project("b", "Alpha", "2027-01-01T00:00:00Z"),
            project("a", "Alpha", "2027-01-01T00:00:00Z"),
            project("c", "Beta", "2027-01-01T00:00:00Z"),
        ];
        let data = catalog(CatalogPhase::Live, projects, Vec::new());
        assert_eq!(pick(&data).as_deref(), Some("a"));
        let projects = vec![
            project("p", "P", "2027-01-01T00:00:00Z"),
            project("q", "Q", "2027-01-01T00:00:00Z"),
        ];
        let threads = vec![thread(
            "retired",
            "q",
            "2027-01-06T00:00:00Z",
            Some("2027-01-07T00:00:00Z"),
        )];
        let data = catalog(CatalogPhase::Live, projects, threads);
        assert_eq!(pick(&data).as_deref(), Some("q"));
    }

    #[test]
    fn b41_b44_b45_home_content_follows_the_live_catalog_and_project_count() {
        let state = HomeState::default();
        assert_eq!(
            state.content(&catalog(CatalogPhase::Empty, Vec::new(), Vec::new())),
            HomeContent::Loading
        );
        assert_eq!(
            state.content(&catalog(CatalogPhase::Held, Vec::new(), Vec::new())),
            HomeContent::Loading
        );
        let live_empty = catalog(CatalogPhase::Live, Vec::new(), Vec::new());
        assert_eq!(state.content(&live_empty), HomeContent::Empty);
        let empty_begin = state.clone().begin(&live_empty);
        assert_eq!(empty_begin.1, None);
        let live_project = catalog(
            CatalogPhase::Live,
            vec![project("p", "Harbor", "2027-01-01T00:00:00Z")],
            Vec::new(),
        );
        assert_eq!(state.content(&live_project), HomeContent::Opening);
        let (pending, request) = state.begin(&live_project);
        let request = request.expect("draft request");
        assert_eq!(request.project_id, "p");
        assert_eq!(pending.pending_request(), Some(&request));
        assert_eq!(pending.content(&live_project), HomeContent::Opening);
    }

    #[test]
    fn b41_e16_home_draft_completion_records_failure_and_retry() {
        let live = catalog(
            CatalogPhase::Live,
            vec![project("p", "Harbor", "2027-01-01T00:00:00Z")],
            Vec::new(),
        );
        let (pending, request) = HomeState::default().begin(&live);
        let request = request.expect("request");
        let (failed, outcome) = pending
            .clone()
            .complete(request.request_id, Err("disk".into()));
        assert_eq!(outcome, HomeDraftCompletion::Failed);
        assert_eq!(
            failed.content(&live),
            HomeContent::Error {
                message: "disk".to_string()
            }
        );
        assert_eq!(failed.clone().begin(&live).1, None);
        let (retrying, again) = failed.retry(&live);
        let again = again.expect("retry request");
        assert!(again.request_id > request.request_id);
        let (opened, outcome) = retrying.complete(again.request_id, Ok("d1".into()));
        assert_eq!(outcome, HomeDraftCompletion::OpenDraft("d1".to_string()));
        assert_eq!(opened.content(&live), HomeContent::Opening);
        assert_eq!(
            opened.complete(again.request_id, Ok("d2".into())).1,
            HomeDraftCompletion::Ignored
        );
    }
}
