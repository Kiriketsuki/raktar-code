//! Pure home route state and project pick of spec 08 B41 to B45 and E16.

use jiff::Timestamp;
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
    live_seen: bool,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            pending: None,
            failure: None,
            next_request_id: FIRST_REQUEST_ID,
            live_seen: false,
        }
    }
}

impl HomeState {
    pub fn content(&self, catalog: &CatalogData) -> HomeContent {
        if catalog.phase != CatalogPhase::Live && !self.live_seen {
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

    pub fn observe_catalog(&mut self, catalog: &CatalogData) {
        if catalog.phase == CatalogPhase::Live {
            self.live_seen = true;
        }
    }

    pub fn pending_request(&self) -> Option<&HomeDraftRequest> {
        self.pending.as_ref()
    }

    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub fn begin(self, catalog: &CatalogData) -> (Self, Option<HomeDraftRequest>) {
        if catalog.phase != CatalogPhase::Live
            || self.pending.is_some()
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
            live_seen: true,
        };
        (next, Some(request))
    }

    pub fn retry(self, catalog: &CatalogData) -> (Self, Option<HomeDraftRequest>) {
        if self.failure.is_none() || catalog.phase != CatalogPhase::Live {
            return (self, None);
        }
        let cleared = Self {
            pending: None,
            failure: None,
            next_request_id: self.next_request_id,
            live_seen: self.live_seen,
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
            live_seen: self.live_seen,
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
            live_seen: self.live_seen,
        }
    }
}

/// Pick the project with the newest activity of spec 08 B42.
/// Slice 1 has one environment, so the environment id is equal for every project.
pub fn pick_project(catalog: &CatalogData) -> Option<HomeProjectPick> {
    let mut candidates: Vec<(Option<Timestamp>, &str, &str)> = catalog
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
            .cmp(&left.0)
            .then_with(|| left.1.cmp(right.1))
            .then_with(|| left.2.cmp(right.2))
    });
    candidates
        .first()
        .map(|(_, _, project_id)| HomeProjectPick {
            project_id: (*project_id).to_string(),
        })
}

fn project_activity_time(catalog: &CatalogData, project: &ProjectRow) -> Option<Timestamp> {
    catalog
        .threads
        .iter()
        .filter(|thread| thread.project_id == project.project_id)
        .filter_map(ThreadRow::activity_time)
        .max()
        .or(project.updated_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn time(value: &str) -> Timestamp {
        value.parse().expect("timestamp")
    }

    fn project(id: &str, title: &str, updated_at: &str) -> ProjectRow {
        ProjectRow {
            project_id: id.to_string(),
            title: title.to_string(),
            workspace_root: String::new(),
            updated_at: Some(time(updated_at)),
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
            retired: false,
            created_at: Some(time(created_at)),
            last_person_message_at: last_person_message_at.map(time),
            provider: String::new(),
            presented_run: None,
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
            r.updated_at = Some(time("2027-01-05T00:00:00Z"));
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
    fn w4_pick_project_compares_parsed_times() {
        let fraction = catalog(
            CatalogPhase::Live,
            vec![
                project("whole", "Whole", "2027-01-01T10:00:00Z"),
                project("fraction", "Fraction", "2027-01-01T10:00:00.5Z"),
            ],
            Vec::new(),
        );
        assert_eq!(pick(&fraction).as_deref(), Some("fraction"));
        let forms = catalog(
            CatalogPhase::Live,
            vec![
                project("b", "Beta", "2027-01-01T00:00:00Z"),
                project("a", "Alpha", "2027-01-01T00:00:00Z"),
            ],
            vec![
                thread("tb", "b", "2027-01-01T01:00:00+01:00", None),
                thread("ta", "a", "2027-01-01T00:00:00Z", None),
            ],
        );
        assert_eq!(pick(&forms).as_deref(), Some("a"));
        let wrong_person_time = thread("t", "a", "2027-01-01T10:00:00Z", None);
        assert_eq!(
            wrong_person_time.activity_time(),
            Some(time("2027-01-01T10:00:00Z"))
        );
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

    #[test]
    fn w3_home_keeps_empty_and_error_while_the_catalog_is_held() {
        let live_empty = catalog(CatalogPhase::Live, Vec::new(), Vec::new());
        let held_empty = catalog(CatalogPhase::Held, Vec::new(), Vec::new());
        let mut state = HomeState::default();
        assert_eq!(state.content(&held_empty), HomeContent::Loading);
        state.observe_catalog(&live_empty);
        assert_eq!(state.content(&live_empty), HomeContent::Empty);
        state.observe_catalog(&held_empty);
        assert_eq!(state.content(&held_empty), HomeContent::Empty);
        assert_eq!(state.clone().begin(&held_empty).1, None);
        state.observe_catalog(&live_empty);
        assert_eq!(state.content(&live_empty), HomeContent::Empty);
    }

    #[test]
    fn w3_home_keeps_error_while_held_and_opens_only_with_live_catalog() {
        let live = catalog(
            CatalogPhase::Live,
            vec![project("p", "Harbor", "2027-01-01T00:00:00Z")],
            Vec::new(),
        );
        let held = catalog(
            CatalogPhase::Held,
            vec![project("p", "Harbor", "2027-01-01T00:00:00Z")],
            Vec::new(),
        );
        let (pending, request) = HomeState::default().begin(&live);
        let request = request.expect("request");
        let (failed, _) = pending.complete(request.request_id, Err("no id".into()));
        let error = HomeContent::Error {
            message: "no id".to_string(),
        };
        assert_eq!(failed.content(&live), error);
        assert_eq!(failed.content(&held), error);
        assert_eq!(failed.clone().retry(&held).1, None);
        let (retrying, again) = failed.retry(&live);
        assert!(again.is_some());
        assert_eq!(retrying.content(&held), HomeContent::Opening);
    }
}
