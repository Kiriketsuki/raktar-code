//! Pure bridge from raktar-client catalog and thread views to app stream data.
//! Spec 14 B11 to B24 and spec 08 B15 to B20.

use std::time::Instant;

use raktar_client::{
    CatalogAction, CatalogEvent, CatalogStreamEvent, CatalogView, ClientError, ThreadAction,
    ThreadEvent, ThreadPhase, ThreadStreamEvent, ThreadView,
};
use raktar_wire::{CATALOG_ROW_ID_FIELD, ErrorPayload};
use serde_json::Value;

use crate::route_view::{CatalogData, ProjectRow, ThreadData, ThreadFailure, ThreadRow};

// The local server binary keeps its version and migration head for one app run.
// raktar-client does not expose the environment profile here, so one stamp is enough.
const CATALOG_SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const CATALOG_MIGRATION_HEAD: Option<i64> = None;
const ID_FIELD: &str = CATALOG_ROW_ID_FIELD;
const TITLE_FIELD: &str = "title";
const PROJECT_ID_FIELD: &str = "project_id";
const PROJECTION_THREAD_FIELD: &str = "thread";

#[derive(Debug, Clone, PartialEq)]
pub enum StreamAction {
    SubscribeCatalog(Option<u64>),
    ReloadCatalog,
    CloseCatalog,
    SubscribeThread {
        thread_id: String,
        cursor: Option<u64>,
        stream_text: bool,
    },
    UnsubscribeThread,
    ReportError(ClientError),
}

#[derive(Debug, Clone)]
struct ThreadStream {
    thread_id: String,
    view: ThreadView,
    failure: Option<ThreadFailure>,
    subscription_open: bool,
    title: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StreamController {
    catalog: CatalogView,
    catalog_subscription_open: bool,
    thread: Option<ThreadStream>,
}

impl Default for StreamController {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamController {
    pub fn new() -> Self {
        Self {
            catalog: CatalogView::new(),
            catalog_subscription_open: false,
            thread: None,
        }
    }

    /// Open the catalog view once for the main window. Spec 14 B11.
    pub fn start(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        let catalog = std::mem::take(&mut self.catalog);
        let (catalog, action) = catalog.apply(CatalogEvent::ViewOpened, now);
        self.catalog = catalog;
        map_catalog_action(&mut self.catalog_subscription_open, action, &mut actions);
        actions
    }

    /// Open one thread subscription and close the previous one. Spec 08 B15, 14 B17.
    pub fn route_changed(&mut self, thread_id: Option<String>, now: Instant) -> Vec<StreamAction> {
        let same = match (&self.thread, &thread_id) {
            (Some(stream), Some(id)) => stream.thread_id == *id,
            (None, None) => true,
            _ => false,
        };
        if same {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if self.thread.take().is_some() {
            actions.push(StreamAction::UnsubscribeThread);
        }
        if let Some(thread_id) = thread_id {
            let mut stream = ThreadStream {
                thread_id,
                view: ThreadView::new(),
                failure: None,
                subscription_open: false,
                title: None,
            };
            let view = std::mem::take(&mut stream.view);
            let (view, action) = view.apply(ThreadEvent::ViewOpened, now);
            stream.view = view;
            map_thread_action(&mut stream, action, &mut actions);
            self.thread = Some(stream);
        }
        actions
    }

    pub fn catalog_event(&mut self, event: CatalogStreamEvent, now: Instant) -> Vec<StreamAction> {
        let (event, closes, error) = match event {
            CatalogStreamEvent::Snapshot(snapshot) => (
                CatalogEvent::Snapshot {
                    snapshot,
                    server_version: CATALOG_SERVER_VERSION.to_string(),
                    migration_head: CATALOG_MIGRATION_HEAD,
                },
                false,
                None,
            ),
            CatalogStreamEvent::Update(update) => (CatalogEvent::Update(update), false, None),
            CatalogStreamEvent::Marker(cursor) => (CatalogEvent::Marker(cursor), false, None),
            CatalogStreamEvent::Error(payload) => (
                CatalogEvent::StreamClosed,
                true,
                Some(ClientError::server(payload)),
            ),
            CatalogStreamEvent::Closed => (CatalogEvent::StreamClosed, true, None),
            CatalogStreamEvent::Failed(error) => (CatalogEvent::StreamClosed, true, Some(error)),
        };
        if closes {
            self.catalog_subscription_open = false;
        }
        let mut actions = Vec::new();
        let catalog = std::mem::take(&mut self.catalog);
        let (catalog, action) = catalog.apply(event, now);
        self.catalog = catalog;
        map_catalog_action(&mut self.catalog_subscription_open, action, &mut actions);
        if let Some(error) = error {
            actions.push(StreamAction::ReportError(error));
        }
        actions
    }

    pub fn thread_event(&mut self, event: ThreadStreamEvent, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        let Some(stream) = self.thread.as_mut() else {
            return actions;
        };
        let (event, closes, failure) = map_thread_stream_event(event);
        if closes {
            stream.subscription_open = false;
        }
        let clear_failure = matches!(
            &event,
            ThreadEvent::Snapshot(_) | ThreadEvent::Marker | ThreadEvent::Reconnect
        );
        if let Some(failure) = failure {
            stream.failure = Some(failure);
        }
        if clear_failure {
            stream.failure = None;
        }
        let view = std::mem::take(&mut stream.view);
        let (view, action) = view.apply(event, now);
        stream.view = view;
        stream.title = thread_title(stream.view.projection());
        map_thread_action(stream, action, &mut actions);
        actions
    }

    /// The connection dropped. Keep the content and mark both views held. Spec 14 B8.
    pub fn connection_lost(&mut self, now: Instant) -> Vec<StreamAction> {
        self.catalog_subscription_open = false;
        let mut actions = Vec::new();
        let catalog = std::mem::take(&mut self.catalog);
        let (catalog, action) = catalog.apply(CatalogEvent::StreamClosed, now);
        self.catalog = catalog;
        map_catalog_action(&mut self.catalog_subscription_open, action, &mut actions);
        if let Some(stream) = self.thread.as_mut() {
            stream.subscription_open = false;
            let view = std::mem::take(&mut stream.view);
            let (view, action) = view.apply(ThreadEvent::StreamClosed, now);
            stream.view = view;
            map_thread_action(stream, action, &mut actions);
        }
        actions
    }

    /// The connection is connected again. Resume streams that closed. Spec 14 B15 and B19.
    pub fn connection_ready(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        if !self.catalog_subscription_open {
            let catalog = std::mem::take(&mut self.catalog);
            let (catalog, action) = catalog.apply(
                CatalogEvent::Reconnect {
                    server_version: CATALOG_SERVER_VERSION.to_string(),
                    migration_head: CATALOG_MIGRATION_HEAD,
                },
                now,
            );
            self.catalog = catalog;
            map_catalog_action(&mut self.catalog_subscription_open, action, &mut actions);
        }
        let needs_thread = self.thread.as_ref().is_some_and(|stream| {
            !stream.subscription_open && stream.view.phase() != ThreadPhase::Deleted
        });
        if needs_thread && let Some(stream) = self.thread.as_mut() {
            let view = std::mem::take(&mut stream.view);
            let (view, action) = view.apply(ThreadEvent::Reconnect, now);
            stream.view = view;
            map_thread_action(stream, action, &mut actions);
        }
        actions
    }

    pub fn catalog_data(&self) -> CatalogData {
        CatalogData {
            phase: self.catalog.phase(),
            projects: self
                .catalog
                .projects()
                .iter()
                .filter_map(project_row)
                .collect(),
            threads: self
                .catalog
                .threads()
                .iter()
                .chain(self.catalog.retired_threads().iter())
                .filter_map(thread_row)
                .collect(),
        }
    }

    pub fn thread_data(&self) -> Option<ThreadData> {
        self.thread.as_ref().map(|stream| ThreadData {
            thread_id: stream.thread_id.clone(),
            phase: stream.view.phase(),
            has_projection: stream.view.projection().is_some(),
            failure: stream.failure.clone(),
            title: stream.title.clone(),
        })
    }
}

fn map_catalog_action(open: &mut bool, action: CatalogAction, actions: &mut Vec<StreamAction>) {
    match action {
        CatalogAction::None => {}
        CatalogAction::Open(cursor) => {
            *open = true;
            actions.push(StreamAction::SubscribeCatalog(cursor));
        }
        CatalogAction::Reload => {
            *open = true;
            actions.push(StreamAction::ReloadCatalog);
        }
        CatalogAction::Close => {
            *open = false;
            actions.push(StreamAction::CloseCatalog);
        }
    }
}

fn map_thread_stream_event(event: ThreadStreamEvent) -> (ThreadEvent, bool, Option<ThreadFailure>) {
    match event {
        ThreadStreamEvent::Snapshot(snapshot) => (ThreadEvent::Snapshot(snapshot), false, None),
        ThreadStreamEvent::Update(update) => (ThreadEvent::Update(update), false, None),
        ThreadStreamEvent::Marker => (ThreadEvent::Marker, false, None),
        ThreadStreamEvent::Error(payload) => (
            ThreadEvent::SubscriptionFailed,
            true,
            Some(failure_from_payload(&payload)),
        ),
        ThreadStreamEvent::Closed => (ThreadEvent::StreamClosed, true, None),
        ThreadStreamEvent::Failed(error) => (
            ThreadEvent::SubscriptionFailed,
            true,
            Some(failure_from_client(&error)),
        ),
    }
}

fn map_thread_action(
    stream: &mut ThreadStream,
    action: ThreadAction,
    actions: &mut Vec<StreamAction>,
) {
    let thread_id = stream.thread_id.clone();
    match action {
        ThreadAction::None => {}
        ThreadAction::Subscribe {
            cursor,
            stream_text,
        } => {
            stream.subscription_open = true;
            actions.push(StreamAction::SubscribeThread {
                thread_id,
                cursor,
                stream_text,
            });
        }
        ThreadAction::FreshSnapshot { stream_text } => {
            stream.subscription_open = true;
            actions.push(StreamAction::SubscribeThread {
                thread_id,
                cursor: None,
                stream_text,
            });
        }
        ThreadAction::Unsubscribe => {
            stream.subscription_open = false;
            actions.push(StreamAction::UnsubscribeThread);
        }
    }
}

fn failure_from_payload(payload: &ErrorPayload) -> ThreadFailure {
    let cause = if payload.message.trim().is_empty() {
        payload.tag.as_str().to_string()
    } else {
        payload.message.clone()
    };
    ThreadFailure { cause }
}

fn failure_from_client(error: &ClientError) -> ThreadFailure {
    let cause = if error.message().trim().is_empty() {
        error.tag().to_string()
    } else {
        error.message().to_string()
    };
    ThreadFailure { cause }
}

fn project_row(value: &Value) -> Option<ProjectRow> {
    let project_id = value.get(ID_FIELD)?.as_str()?.to_string();
    let title = value
        .get(TITLE_FIELD)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(ProjectRow { project_id, title })
}

fn thread_row(value: &Value) -> Option<ThreadRow> {
    let thread_id = value.get(ID_FIELD)?.as_str()?.to_string();
    let project_id = value
        .get(PROJECT_ID_FIELD)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = value
        .get(TITLE_FIELD)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(ThreadRow {
        thread_id,
        project_id,
        title,
    })
}

fn thread_title(projection: Option<&Value>) -> Option<String> {
    projection
        .and_then(|value| value.get(PROJECTION_THREAD_FIELD))
        .and_then(|thread| thread.get(TITLE_FIELD))
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_client::CatalogPhase;
    use raktar_wire::{
        CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot,
        CatalogUpdate, ErrorTag, ThreadSnapshot,
    };
    use serde_json::json;

    fn apply_actions(
        open_catalog: &mut bool,
        open_thread: &mut Option<String>,
        actions: &[StreamAction],
    ) {
        for action in actions {
            match action {
                StreamAction::SubscribeCatalog(_) | StreamAction::ReloadCatalog => {
                    assert!(!*open_catalog, "catalog subscription opened twice");
                    *open_catalog = true;
                }
                StreamAction::CloseCatalog => {
                    assert!(*open_catalog, "catalog subscription closed twice");
                    *open_catalog = false;
                }
                StreamAction::SubscribeThread { thread_id, .. } => {
                    assert!(open_thread.is_none(), "thread subscription opened twice");
                    *open_thread = Some(thread_id.clone());
                }
                StreamAction::UnsubscribeThread => {
                    assert!(open_thread.take().is_some(), "thread closed twice");
                }
                StreamAction::ReportError(_) => {}
            }
        }
    }

    fn snapshot() -> CatalogSnapshot {
        CatalogSnapshot {
            cursor: 1,
            projects: vec![json!({"id": "p1", "title": "Work"})],
            threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
            retired_threads: Vec::new(),
        }
    }

    #[test]
    fn b11_b17_r1_7_one_catalog_and_one_thread_subscription_with_no_leak() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        let mut catalog_open = false;
        let mut thread_open: Option<String> = None;
        let start = controller.start(now);
        apply_actions(&mut catalog_open, &mut thread_open, &start);
        assert!(catalog_open);
        assert!(thread_open.is_none());
        let first = controller.route_changed(Some("t1".to_string()), now);
        apply_actions(&mut catalog_open, &mut thread_open, &first);
        assert_eq!(thread_open.as_deref(), Some("t1"));
        for index in 0..20 {
            let route = format!("thread-{index}");
            let actions = controller.route_changed(Some(route.clone()), now);
            assert!(
                actions
                    .iter()
                    .any(|action| matches!(action, StreamAction::UnsubscribeThread))
            );
            apply_actions(&mut catalog_open, &mut thread_open, &actions);
            assert_eq!(thread_open.as_deref(), Some(route.as_str()));
            assert!(catalog_open);
        }
        let close = controller.route_changed(None, now);
        apply_actions(&mut catalog_open, &mut thread_open, &close);
        assert!(thread_open.is_none());
        assert!(catalog_open);
        let again = controller.route_changed(None, now);
        assert!(again.is_empty());
    }

    #[test]
    fn open_live_thread(controller: &mut StreamController, now: Instant) {
        let _ = controller.start(now);
        let _ = controller.route_changed(Some("t1".to_string()), now);
        let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(snapshot()), now);
        let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
        let thread_snapshot = ThreadSnapshot {
            cursor: 4,
            projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
            older_page_token: None,
            has_older_items: None,
        };
        let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot), now);
        let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    }

    #[test]
    fn b17_r1_3_controller_keeps_data_over_a_reconnect() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        open_live_thread(&mut controller, now);
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Live);
        assert_eq!(
            controller.thread_data().and_then(|data| data.title),
            Some("Alpha".to_string())
        );
        let lost = controller.connection_lost(now);
        assert!(lost.is_empty());
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Held);
        let held = controller.thread_data().expect("held thread data");
        assert_eq!(held.phase, ThreadPhase::Held);
        assert!(held.has_projection);
        assert_eq!(controller.catalog_data().threads.len(), 1);
        let ready = controller.connection_ready(now);
        assert!(
            ready
                .iter()
                .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(1))))
        );
        assert!(ready.iter().any(|action| matches!(
            action,
            StreamAction::SubscribeThread {
                cursor: Some(4),
                ..
            }
        )));
    }

    #[test]
    fn b18_e5_e6_r1_3_controller_reports_thread_failure_and_catalog_removal() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        open_live_thread(&mut controller, now);
        let _ = controller.thread_event(
            ThreadStreamEvent::Error(ErrorPayload::new(ErrorTag::InternalError, "boom")),
            now,
        );
        let failed = controller.thread_data().expect("failed thread data");
        assert_eq!(
            failed.failure.map(|failure| failure.cause),
            Some("boom".to_string())
        );
        let removed = CatalogUpdate {
            cursor: 2,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
                location: Some(CatalogLocation::Active),
                record: None,
                id: Some("t1".to_string()),
            }),
        };
        let _ = controller.catalog_event(CatalogStreamEvent::Update(removed), now);
        assert!(controller.catalog_data().thread("t1").is_none());
    }

    #[test]
    fn b16_catalog_rows_and_projection_title_are_plain_data() {
        let value = json!({"id": "t9", "project_id": "p9", "title": "Nine"});
        let row = thread_row(&value).expect("thread row");
        assert_eq!(row.thread_id, "t9");
        assert_eq!(row.project_id, "p9");
        assert_eq!(row.title, "Nine");
        assert!(thread_row(&json!({"title": "No id"})).is_none());
        let title = thread_title(Some(&json!({"thread": {"title": "Renamed"}})));
        assert_eq!(title.as_deref(), Some("Renamed"));
    }

    #[test]
    fn b19_r1_3_report_catalog_stream_error_as_a_value() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        let _ = controller.start(now);
        let actions = controller.catalog_event(
            CatalogStreamEvent::Failed(ClientError::protocol("bad catalog")),
            now,
        );
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, StreamAction::ReportError(_)))
        );
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Empty);
    }
}
