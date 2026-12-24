//! Pure route history, route results and top bar titles of spec 08 B14 to B20.

use raktar_client::{CatalogPhase, ThreadPhase};

pub use crate::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadFailure, ThreadRow};
use crate::home_route::{HomeContent, HomeDraftCompletion, HomeDraftRequest, HomeState};
pub use crate::route_history::RouteHistory;
pub use crate::thread_data::{ItemOverride, ItemOverrides};
use crate::thread_status::ThreadStatus;
use crate::window_title::window_title;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Thread {
        environment_id: String,
        thread_id: String,
    },
    Draft {
        draft_id: String,
    },
    Unknown,
}

impl Route {
    pub fn thread_id(&self) -> Option<&str> {
        match self {
            Self::Thread { thread_id, .. } => Some(thread_id.as_str()),
            Self::Home | Self::Draft { .. } | Self::Unknown => None,
        }
    }

    pub fn draft_id(&self) -> Option<&str> {
        match self {
            Self::Draft { draft_id } => Some(draft_id.as_str()),
            Self::Home | Self::Thread { .. } | Self::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteAction {
    Open,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteContent {
    Home(HomeContent),
    Draft {
        draft_id: String,
    },
    Thread {
        environment_id: String,
        thread_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteResult {
    Loading,
    Ready(RouteContent),
    ReturnHome,
    Failed(ThreadFailure),
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopBarContent {
    pub project_title: Option<String>,
    pub thread_title: Option<String>,
    pub thread_status: Option<ThreadStatus>,
}

pub fn resolve_route(
    route: &Route,
    catalog: &CatalogData,
    thread: Option<&ThreadData>,
) -> RouteResult {
    resolve_route_with(route, catalog, thread, &HomeState::default())
}

fn resolve_route_with(
    route: &Route,
    catalog: &CatalogData,
    thread: Option<&ThreadData>,
    home: &HomeState,
) -> RouteResult {
    match route {
        Route::Home => RouteResult::Ready(RouteContent::Home(home.content(catalog))),
        Route::Draft { draft_id } => RouteResult::Ready(RouteContent::Draft {
            draft_id: draft_id.clone(),
        }),
        Route::Unknown => RouteResult::NotFound,
        Route::Thread {
            environment_id,
            thread_id,
        } => resolve_thread(environment_id, thread_id, catalog, thread),
    }
}

fn resolve_thread(
    environment_id: &str,
    thread_id: &str,
    catalog: &CatalogData,
    thread: Option<&ThreadData>,
) -> RouteResult {
    let matching = thread.filter(|data| data.thread_id == thread_id);
    let phase = matching.map_or(ThreadPhase::Empty, |data| data.phase);
    let loaded = matching.is_some_and(|data| data.has_projection);
    let row = catalog.thread(thread_id);
    let catalog_excludes = catalog.phase == CatalogPhase::Live && row.is_none();
    let detail_absent = matching.is_some_and(|data| data.absent) || phase == ThreadPhase::Deleted;
    if catalog_excludes && detail_absent {
        return RouteResult::ReturnHome;
    }
    if let Some(failure) = matching.and_then(|data| data.failure.as_ref())
        && !loaded
    {
        return RouteResult::Failed(failure.clone());
    }
    let ready = row.is_some() || loaded || matches!(phase, ThreadPhase::Held | ThreadPhase::Live);
    if ready {
        RouteResult::Ready(RouteContent::Thread {
            environment_id: environment_id.to_string(),
            thread_id: thread_id.to_string(),
        })
    } else {
        RouteResult::Loading
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteView {
    history: RouteHistory,
    catalog: CatalogData,
    thread: Option<ThreadData>,
    home: HomeState,
}

impl Default for RouteView {
    fn default() -> Self {
        Self::new()
    }
}

impl RouteView {
    pub fn new() -> Self {
        Self {
            history: RouteHistory::new(),
            catalog: CatalogData::default(),
            thread: None,
            home: HomeState::default(),
        }
    }

    pub fn history(&self) -> &RouteHistory {
        &self.history
    }

    pub fn route(&self) -> &Route {
        self.history.current()
    }

    pub fn catalog(&self) -> &CatalogData {
        &self.catalog
    }

    pub fn thread(&self) -> Option<&ThreadData> {
        self.thread.as_ref()
    }

    pub fn home_state(&self) -> &HomeState {
        &self.home
    }

    pub fn open(mut self, route: Route) -> Self {
        let changed = route != *self.history.current();
        self.history = self.history.open(route.clone());
        if changed {
            self.home = self.home.reset();
        }
        self.keep_thread_for(&route);
        self.settle()
    }

    pub fn replace(mut self, route: Route) -> Self {
        let changed = route != *self.history.current();
        self.history = self.history.replace(route.clone());
        if changed {
            self.home = self.home.reset();
        }
        self.keep_thread_for(&route);
        self.settle()
    }

    pub fn apply_catalog(mut self, catalog: CatalogData) -> Self {
        self.home.observe_catalog(&catalog);
        self.catalog = catalog;
        self.settle()
    }

    pub fn apply_thread(mut self, thread: Option<ThreadData>) -> Self {
        match thread {
            Some(data) => {
                if self.route().thread_id() != Some(data.thread_id.as_str()) {
                    return self;
                }
                self.thread = Some(data);
            }
            None => self.thread = None,
        }
        self.settle()
    }

    pub fn result(&self) -> RouteResult {
        resolve_route_with(
            self.route(),
            &self.catalog,
            self.thread.as_ref(),
            &self.home,
        )
    }

    pub fn begin_home_draft(self) -> (Self, Option<HomeDraftRequest>) {
        if self.route() != &Route::Home {
            return (self, None);
        }
        let (home, request) = self.home.begin(&self.catalog);
        (Self { home, ..self }, request)
    }

    pub fn retry_home_draft(self) -> (Self, Option<HomeDraftRequest>) {
        if self.route() != &Route::Home {
            return (self, None);
        }
        let (home, request) = self.home.retry(&self.catalog);
        (Self { home, ..self }, request)
    }

    pub fn complete_home_draft(self, request_id: u64, result: Result<String, String>) -> Self {
        if self.route() != &Route::Home {
            return self;
        }
        let (home, completion) = self.home.complete(request_id, result);
        let next = Self { home, ..self };
        match completion {
            HomeDraftCompletion::OpenDraft(draft_id) => next.replace(Route::Draft { draft_id }),
            HomeDraftCompletion::Failed | HomeDraftCompletion::Ignored => next,
        }
    }

    pub fn top_bar(&self) -> TopBarContent {
        let Some(thread_id) = self.route().thread_id() else {
            return TopBarContent::default();
        };
        let row = self.catalog.thread(thread_id);
        let thread_title = self
            .thread
            .as_ref()
            .filter(|data| data.thread_id == thread_id)
            .and_then(|data| non_blank(data.title.as_deref()))
            .map(str::to_string)
            .or_else(|| {
                row.and_then(|thread| non_blank(Some(thread.title.as_str())))
                    .map(str::to_string)
            });
        let project_title = row
            .and_then(|thread| self.catalog.project(&thread.project_id))
            .and_then(|project| non_blank(Some(project.title.as_str())))
            .map(str::to_string);
        let thread_status = row.and_then(|thread| {
            ThreadStatus::from_presented_run(
                thread.presented_run.as_ref().map(|run| run.status.as_str()),
            )
        });
        TopBarContent {
            project_title,
            thread_title,
            thread_status,
        }
    }

    pub fn window_title(&self) -> String {
        let top = self.top_bar();
        window_title(top.project_title.as_deref(), top.thread_title.as_deref())
    }

    fn keep_thread_for(&mut self, route: &Route) {
        let keep = route.thread_id().is_some_and(|thread_id| {
            self.thread
                .as_ref()
                .is_some_and(|data| data.thread_id == thread_id)
        });
        if !keep {
            self.thread = None;
        }
    }

    fn settle(mut self) -> Self {
        if matches!(self.result(), RouteResult::ReturnHome) {
            self.history = self.history.replace(Route::Home);
            self.thread = None;
            self.home = self.home.reset();
        }
        self
    }
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn thread_route(thread_id: &str) -> Route {
        Route::Thread {
            environment_id: "env-1".to_string(),
            thread_id: thread_id.to_string(),
        }
    }

    fn project(project_id: &str, title: &str) -> ProjectRow {
        ProjectRow {
            project_id: project_id.to_string(),
            title: title.to_string(),
            workspace_root: String::new(),
            updated_at: Some(time("2027-01-01T00:00:00Z")),
        }
    }

    fn thread_row(thread_id: &str, project_id: &str, title: &str) -> ThreadRow {
        ThreadRow {
            thread_id: thread_id.to_string(),
            project_id: project_id.to_string(),
            title: title.to_string(),
            retired: false,
            created_at: Some(time("2027-01-01T00:00:00Z")),
            last_person_message_at: None,
            ..Default::default()
        }
    }

    fn time(value: &str) -> jiff::Timestamp {
        value.parse().expect("timestamp")
    }

    fn catalog(phase: CatalogPhase) -> CatalogData {
        CatalogData {
            phase,
            projects: vec![project("p1", "Work")].into(),
            threads: vec![
                thread_row("t1", "p1", "Alpha"),
                thread_row("t2", "p1", "Beta"),
            ]
            .into(),
        }
    }

    fn thread_data(thread_id: &str, phase: ThreadPhase) -> ThreadData {
        ThreadData {
            thread_id: thread_id.to_string(),
            revision: 0,
            phase,
            has_projection: true,
            failure: None,
            absent: false,
            title: None,
            note: None,
            projection: None,
            item_overrides: None,
        }
    }

    fn owned_entries(history: &RouteHistory) -> Vec<Route> {
        history.entries().into_iter().cloned().collect()
    }

    #[test]
    fn b15_b16_a8_route_names_one_environment_and_one_thread() {
        let route = thread_route("t1");
        assert_eq!(route.thread_id(), Some("t1"));
        match route {
            Route::Thread {
                environment_id,
                thread_id,
            } => {
                assert_eq!(environment_id, "env-1");
                assert_eq!(thread_id, "t1");
            }
            other => panic!("expected a thread route, got {other:?}"),
        }
        assert_eq!(Route::Home.thread_id(), None);
    }

    #[test]
    fn b19_b35_to_b40_a21_history_starts_home_and_stays_non_empty() {
        let history = RouteHistory::new();
        assert_eq!(owned_entries(&history), vec![Route::Home]);
        let one = history.open(thread_route("t1"));
        assert_eq!(owned_entries(&one), vec![Route::Home, thread_route("t1")]);
        let same = one.open(thread_route("t1"));
        assert_eq!(same.entries(), one.entries());
        let two = one.open(thread_route("t2"));
        assert_eq!(two.entries().len(), 3);
        let replaced = two.replace(Route::Home);
        assert_eq!(replaced.entries().len(), 3);
        assert_eq!(replaced.current(), &Route::Home);
        assert!(
            replaced
                .entries()
                .iter()
                .all(|route| *route != &thread_route("t2"))
        );
        assert_eq!(history.replace(Route::Home).entries().len(), 1);
    }

    #[test]
    fn b38_b39_a21_replace_and_settings_cases_keep_the_entry_count() {
        let mut history = RouteHistory::new();
        history = history.open(thread_route("t1"));
        history = history.open(thread_route("t2"));
        let before = history.entries().len();
        history = history.replace(Route::Draft {
            draft_id: "d1".to_string(),
        });
        assert_eq!(history.entries().len(), before);
        assert_eq!(
            history.current(),
            &Route::Draft {
                draft_id: "d1".to_string(),
            }
        );
        let home = history.replace(Route::Home);
        assert_eq!(home.entries().len(), before);
        assert_eq!(home.current(), &Route::Home);
        assert!(!RouteHistory::new().entries().is_empty());
    }

    #[test]
    fn b17_e5_a9_r1_2_missing_thread_waits_for_live_catalog_and_detail() {
        let route = thread_route("missing");
        assert_eq!(
            resolve_route(&route, &CatalogData::default(), None),
            RouteResult::Loading
        );
        let held = catalog(CatalogPhase::Held);
        assert_eq!(resolve_route(&route, &held, None), RouteResult::Loading);
        let live = catalog(CatalogPhase::Live);
        assert_eq!(resolve_route(&route, &live, None), RouteResult::Loading);
        let unknown = ThreadData {
            has_projection: false,
            absent: true,
            ..thread_data("missing", ThreadPhase::Synchronizing)
        };
        assert_eq!(
            resolve_route(&route, &live, Some(&unknown)),
            RouteResult::ReturnHome
        );
        let view = RouteView::new()
            .open(thread_route("t1"))
            .open(route)
            .apply_catalog(live)
            .apply_thread(Some(unknown));
        assert_eq!(view.route(), &Route::Home);
        assert_eq!(view.history().entries().len(), 3);
        assert!(
            view.history()
                .entries()
                .iter()
                .all(|item| *item != &thread_route("missing"))
        );
        let ready = RouteView::new()
            .open(thread_route("t1"))
            .apply_catalog(catalog(CatalogPhase::Live));
        let removed = ready.apply_catalog(CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![project("p1", "Work")].into(),
            threads: Vec::new().into(),
        });
        assert_eq!(removed.route(), &thread_route("t1"));
        assert_eq!(removed.result(), RouteResult::Loading);
    }

    #[test]
    fn b17_e5_r1_3_deleted_thread_returns_home_after_catalog_removal() {
        let route = thread_route("t1");
        let view = RouteView::new()
            .open(route.clone())
            .apply_catalog(catalog(CatalogPhase::Live))
            .apply_thread(Some(thread_data("t1", ThreadPhase::Live)));
        assert!(matches!(view.result(), RouteResult::Ready(_)));
        let mut deleted_data = thread_data("t1", ThreadPhase::Deleted);
        deleted_data.has_projection = false;
        let deleted = view.apply_thread(Some(deleted_data));
        assert_eq!(deleted.route(), &route);
        let gone = deleted.apply_catalog(CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![project("p1", "Work")].into(),
            threads: Vec::new().into(),
        });
        assert_eq!(gone.route(), &Route::Home);
        assert_eq!(gone.history().entries().len(), 2);
        assert!(
            gone.history()
                .entries()
                .iter()
                .all(|route| **route == Route::Home)
        );
    }

    #[test]
    fn b17_b18_e6_a10_r1_3_route_follows_loading_ready_reconnect_and_failure() {
        let route = thread_route("t1");
        let loading = RouteView::new().open(route.clone());
        assert_eq!(loading.result(), RouteResult::Loading);
        let ready = loading.clone().apply_catalog(catalog(CatalogPhase::Live));
        assert!(matches!(
            ready.result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        let reconnecting = ready.clone().apply_catalog(catalog(CatalogPhase::Held));
        assert!(matches!(
            reconnecting.result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        let failed_data = ThreadData {
            failure: Some(ThreadFailure {
                cause: "server error".to_string(),
            }),
            has_projection: false,
            ..thread_data("t1", ThreadPhase::Synchronizing)
        };
        let failed = ready.apply_thread(Some(failed_data));
        assert_eq!(
            failed.result(),
            RouteResult::Failed(ThreadFailure {
                cause: "server error".to_string()
            })
        );
        let detail_ready =
            loading.apply_thread(Some(thread_data("t1", ThreadPhase::Synchronizing)));
        assert!(matches!(
            detail_ready.result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
    }

    #[test]
    fn b17_r1_3_a_late_answer_for_the_first_thread_never_shows_in_the_second() {
        let first = thread_route("t1");
        let second = thread_route("t2");
        let view = RouteView::new()
            .apply_catalog(catalog(CatalogPhase::Live))
            .open(first)
            .apply_thread(Some(thread_data("t1", ThreadPhase::Live)))
            .open(second);
        assert!(matches!(
            view.result(),
            RouteResult::Ready(RouteContent::Thread { thread_id, .. }) if thread_id == "t2"
        ));
        let late = view.apply_thread(Some(ThreadData {
            thread_id: "t1".to_string(),
            revision: 0,
            phase: ThreadPhase::Live,
            has_projection: true,
            failure: None,
            absent: false,
            title: Some("Alpha".to_string()),
            note: None,
            projection: None,
            item_overrides: None,
        }));
        assert!(matches!(
            late.result(),
            RouteResult::Ready(RouteContent::Thread { thread_id, .. }) if thread_id == "t2"
        ));
        assert_eq!(late.top_bar().thread_title.as_deref(), Some("Beta"));
    }

    #[test]
    fn b19_e7_a10_r1_4_unknown_shows_not_found_and_draft_shows_draft() {
        assert_eq!(
            resolve_route(&Route::Unknown, &CatalogData::default(), None),
            RouteResult::NotFound
        );
        let draft = RouteView::new().open(Route::Draft {
            draft_id: "d1".to_string(),
        });
        assert_eq!(
            draft.result(),
            RouteResult::Ready(RouteContent::Draft {
                draft_id: "d1".to_string()
            })
        );
        let home = draft.replace(Route::Home);
        assert_eq!(
            home.result(),
            RouteResult::Ready(RouteContent::Home(HomeContent::Loading))
        );
        assert_eq!(home.history().entries().len(), 2);
        assert!(
            home.history()
                .entries()
                .iter()
                .all(|route| *route != &Route::Unknown)
        );
    }

    #[test]
    fn b14_b20_a11_r1_5_top_bar_and_window_title_follow_real_and_renamed_titles() {
        let view = RouteView::new()
            .open(thread_route("t1"))
            .apply_catalog(catalog(CatalogPhase::Live));
        assert_eq!(
            view.top_bar(),
            TopBarContent {
                project_title: Some("Work".to_string()),
                thread_title: Some("Alpha".to_string()),
                thread_status: Some(ThreadStatus::Idle),
            }
        );
        assert_eq!(view.window_title(), "Work / Alpha");
        let mut renamed = catalog(CatalogPhase::Live);
        if let Some(row) = Arc::make_mut(&mut renamed.threads).get_mut(0) {
            row.title = "Gamma".to_string();
        }
        let view = view.apply_catalog(renamed);
        assert_eq!(view.top_bar().thread_title.as_deref(), Some("Gamma"));
        assert_eq!(view.window_title(), "Work / Gamma");
        let mut blank = catalog(CatalogPhase::Live);
        if let Some(row) = Arc::make_mut(&mut blank.threads).get_mut(0) {
            row.title = "   ".to_string();
        }
        let view = view.apply_catalog(blank);
        assert_eq!(view.window_title(), crate::texts::APP_DISPLAY_NAME);
        assert_eq!(
            RouteView::new().window_title(),
            crate::texts::APP_DISPLAY_NAME
        );
        assert_eq!(RouteView::new().top_bar(), TopBarContent::default());
    }

    #[test]
    fn b14_b20_r1_5_thread_title_from_the_thread_view_wins_over_the_catalog_row() {
        let view = RouteView::new()
            .open(thread_route("t1"))
            .apply_catalog(catalog(CatalogPhase::Live))
            .apply_thread(Some(ThreadData {
                thread_id: "t1".to_string(),
                revision: 0,
                phase: ThreadPhase::Live,
                has_projection: true,
                failure: None,
                absent: false,
                title: Some("Projection title".to_string()),
                note: None,
                projection: None,
                item_overrides: None,
            }));
        assert_eq!(
            view.top_bar().thread_title.as_deref(),
            Some("Projection title")
        );
    }

    #[test]
    fn b17_e10_r1_2_missing_needs_live_catalog_and_detail_absence() {
        let route = thread_route("t9");
        let live = CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![project("p1", "Work")].into(),
            threads: Vec::new().into(),
        };
        let loading = ThreadData {
            has_projection: false,
            ..thread_data("t9", ThreadPhase::Synchronizing)
        };
        assert_eq!(
            resolve_route(&route, &live, Some(&loading)),
            RouteResult::Loading
        );
        let unknown = ThreadData {
            absent: true,
            ..loading.clone()
        };
        assert_eq!(
            resolve_route(&route, &live, Some(&unknown)),
            RouteResult::ReturnHome
        );
        let loaded = ThreadData {
            has_projection: true,
            phase: ThreadPhase::Live,
            ..loading.clone()
        };
        assert!(matches!(
            resolve_route(&route, &live, Some(&loaded)),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        let listed = CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![project("p1", "Work")].into(),
            threads: vec![thread_row("t9", "p1", "Nine")].into(),
        };
        let result = resolve_route(&route, &listed, Some(&unknown));
        assert!(matches!(
            result,
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        assert!(!matches!(result, RouteResult::Failed(_)));
    }

    #[test]
    fn b18_e9_r1_4_failure_view_only_for_a_thread_that_never_loaded() {
        let route = thread_route("t1");
        let live = catalog(CatalogPhase::Live);
        let failure = ThreadFailure {
            cause: "server error".to_string(),
        };
        let never = ThreadData {
            thread_id: "t1".to_string(),
            revision: 0,
            phase: ThreadPhase::Synchronizing,
            has_projection: false,
            failure: Some(failure.clone()),
            absent: false,
            title: None,
            note: None,
            projection: None,
            item_overrides: None,
        };
        assert_eq!(
            resolve_route(&route, &live, Some(&never)),
            RouteResult::Failed(failure.clone())
        );
        let loaded = ThreadData {
            has_projection: true,
            failure: Some(failure),
            ..never
        };
        assert!(matches!(
            resolve_route(&route, &live, Some(&loaded)),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
    }

    #[test]
    fn b17_e5_q1_r1_2_missing_goes_home_even_with_old_content() {
        let route = thread_route("t1");
        let view = RouteView::new()
            .open(route.clone())
            .apply_catalog(catalog(CatalogPhase::Live))
            .apply_thread(Some(thread_data("t1", ThreadPhase::Live)));
        let held = view
            .clone()
            .apply_catalog(catalog(CatalogPhase::Held))
            .apply_thread(Some(thread_data("t1", ThreadPhase::Held)));
        assert!(matches!(
            held.result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        let live_without = CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![project("p1", "Work")].into(),
            threads: vec![thread_row("t2", "p1", "Beta")].into(),
        };
        let stale = held.apply_catalog(live_without.clone());
        assert!(matches!(
            stale.result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        ));
        let mut unknown = thread_data("t1", ThreadPhase::Synchronizing);
        unknown.absent = true;
        let gone = stale.apply_thread(Some(unknown));
        assert_eq!(gone.route(), &Route::Home);
        assert_eq!(gone.history().entries().len(), 2);
        let mut deleted = thread_data("t1", ThreadPhase::Deleted);
        deleted.has_projection = true;
        assert_eq!(
            resolve_route(&route, &live_without, Some(&deleted)),
            RouteResult::ReturnHome
        );
    }
}
